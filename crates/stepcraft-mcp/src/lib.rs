//! stepcraft-mcp: a Model Context Protocol server over the StepStream config
//! API ([`stepcraft_config::ConfigStore`]). See docs/SPEC.md and README.md.
//!
//! Transport: newline-delimited JSON-RPC 2.0 over stdio. The protocol logic is
//! transport-free ([`McpServer::handle_message`]) so the game can embed the
//! server and tests can drive it in memory.
//!
//! Protocol versions: the `initialize` handshake (up to `2025-11-25`) and the
//! stateless `2026-07-28` lifecycle (`server/discover` plus per-request
//! `_meta`) are both supported.
//!
//! ```
//! use stepcraft_mcp::McpServer;
//! let dir = tempfile::tempdir().unwrap();
//! let store = stepcraft_config::ConfigStore::open(dir.path()).unwrap();
//! let mut server = McpServer::new(store);
//! let reply = server.handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#).unwrap();
//! assert_eq!(reply, r#"{"id":1,"jsonrpc":"2.0","result":{}}"#);
//! ```

#![forbid(unsafe_code)]

pub mod optimizer;
pub mod tools;

use std::io::{self, BufRead, Write};
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::{json, Map, Value};
use stepcraft_config::ConfigStore;
use stepcraft_pack_optimizer::job::Manager as OptimizerJobs;

/// Newest protocol revision this server speaks.
pub const LATEST_PROTOCOL_VERSION: &str = "2026-07-28";
/// Newest revision that uses the `initialize` handshake; answered to clients
/// that ask `initialize` for a version this server doesn't know.
pub const LATEST_HANDSHAKE_VERSION: &str = "2025-11-25";
/// First revision with per-request `_meta` instead of `initialize`.
pub const STATELESS_VERSION: &str = "2026-07-28";
/// Every supported revision, oldest first.
pub const SUPPORTED_VERSIONS: [&str; 5] = [
    "2024-11-05",
    "2025-03-26",
    "2025-06-18",
    "2025-11-25",
    "2026-07-28",
];

const META_PROTOCOL_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CLIENT_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

/// JSON-RPC / MCP error codes.
pub mod codes {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
    pub const UNSUPPORTED_PROTOCOL_VERSION: i64 = -32022;
}

const INSTRUCTIONS: &str =
    "StepStream dance game configuration. Use settings_list to discover every \
settable path (with type, allowed values and current value), then settings_get / settings_set. \
Launcher presets (speed mod, min / nominal / max difficulty, play mode) have launcher_* tools; input bindings \
have bindings_list / binding_add / binding_remove. Theme colours, player colours and the note skin are \
settings (settings.theme.*, settings.gameplay.noteskin) with theme_get / theme_set as shortcuts. The song pack \
optimizer (optimizer_packs, optimizer_start, optimizer_status, optimizer_cancel, optimizer_apply, optimizer_discard) makes \
a smaller copy of a pack in the background and only replaces the pack when asked, keeping the original as a backup. Changes are saved immediately and a running \
game reloads them live. Game-control tools only work while the game is running.";

/// Live game hooks, implemented by the game when it embeds the server.
/// Without one, game/input/songs/calibration tools answer
/// "not available until the game is running".
pub trait GameControl: Send {
    /// Run a game tool (`game_state`, `songs_list`, ...). `Ok(None)` means
    /// this tool isn't supported by the running game.
    fn call(&mut self, tool: &str, args: &Value) -> Result<Option<Value>, String>;
}

/// A JSON-RPC error.
#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
    pub data: Option<Value>,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        RpcError {
            code,
            message: message.into(),
            data: None,
        }
    }

    fn to_json(&self) -> Value {
        let mut e = json!({ "code": self.code, "message": self.message });
        if let Some(d) = &self.data {
            e["data"] = d.clone();
        }
        e
    }
}

/// The MCP server. Cheap to construct; holds the config store behind a mutex
/// so an embedding game can share it.
pub struct McpServer {
    store: Arc<Mutex<ConfigStore>>,
    game: Option<Box<dyn GameControl>>,
    /// Version agreed in `initialize`, if the client used the handshake.
    negotiated: Option<String>,
    /// Song pack optimizer jobs (`optimizer_*` tools).
    optimizer: OptimizerJobs,
    /// The optimizer is this server's own: a running job is cancelled when
    /// the server is dropped.
    owns_optimizer: bool,
}

impl McpServer {
    /// Serve over a store this server owns.
    pub fn new(store: ConfigStore) -> Self {
        Self::shared(Arc::new(Mutex::new(store)))
    }

    /// Serve over a store shared with the game.
    pub fn shared(store: Arc<Mutex<ConfigStore>>) -> Self {
        McpServer {
            store,
            game: None,
            negotiated: None,
            optimizer: OptimizerJobs::new(),
            owns_optimizer: true,
        }
    }

    /// Share the game's optimizer jobs, so the Settings screen and MCP see
    /// one job (the game cancels it when it quits).
    pub fn with_optimizer(mut self, jobs: OptimizerJobs) -> Self {
        self.optimizer = jobs;
        self.owns_optimizer = false;
        self
    }

    /// This server's optimizer jobs.
    pub fn optimizer(&self) -> &OptimizerJobs {
        &self.optimizer
    }

    /// Attach live game hooks.
    pub fn with_game(mut self, game: Box<dyn GameControl>) -> Self {
        self.game = Some(game);
        self
    }

    /// Lock the config store.
    pub fn store(&self) -> MutexGuard<'_, ConfigStore> {
        self.store.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The protocol version agreed by `initialize`, if any.
    pub fn negotiated_version(&self) -> Option<&str> {
        self.negotiated.as_deref()
    }

    /// Handle one line of input. Returns the line to write back, if any.
    pub fn handle_line(&mut self, line: &str) -> Option<String> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }
        let reply = match serde_json::from_str::<Value>(line) {
            Ok(msg) => self.handle_message(msg)?,
            Err(e) => error_response(
                Value::Null,
                &RpcError::new(codes::PARSE_ERROR, format!("parse error: {e}")),
            ),
        };
        Some(reply.to_string())
    }

    /// Handle one parsed JSON-RPC message (or batch). Returns the response,
    /// or `None` for notifications and client responses.
    pub fn handle_message(&mut self, msg: Value) -> Option<Value> {
        if let Value::Array(batch) = msg {
            if batch.is_empty() {
                return Some(error_response(
                    Value::Null,
                    &RpcError::new(codes::INVALID_REQUEST, "empty batch"),
                ));
            }
            let out: Vec<Value> = batch
                .into_iter()
                .filter_map(|m| self.handle_message(m))
                .collect();
            return (!out.is_empty()).then_some(Value::Array(out));
        }
        let Value::Object(obj) = msg else {
            return Some(error_response(
                Value::Null,
                &RpcError::new(codes::INVALID_REQUEST, "expected a JSON-RPC object"),
            ));
        };
        let id = obj.get("id").cloned();
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            // A response to something we sent (we send nothing), or garbage.
            if id.is_some() && (obj.contains_key("result") || obj.contains_key("error")) {
                return None;
            }
            return Some(error_response(
                id.unwrap_or(Value::Null),
                &RpcError::new(codes::INVALID_REQUEST, "missing method"),
            ));
        };
        let params = obj.get("params").cloned().unwrap_or(Value::Null);
        let Some(id) = id else {
            // Notification: notifications/initialized, notifications/cancelled, ... nothing to do.
            return None;
        };
        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Some(error_response(
                id,
                &RpcError::new(codes::INVALID_REQUEST, "jsonrpc must be \"2.0\""),
            ));
        }
        Some(match self.dispatch(method, &params) {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(e) => error_response(id, &e),
        })
    }

    fn dispatch(&mut self, method: &str, params: &Value) -> Result<Value, RpcError> {
        if method == "initialize" {
            return Ok(self.initialize(params));
        }
        let stateless = check_request_meta(params, method == "server/discover")?;
        let mut result = match method {
            "server/discover" => discover(),
            "ping" => json!({}),
            "tools/list" => {
                let mut r = json!({ "tools": tools::list() });
                if stateless {
                    r["ttlMs"] = json!(0);
                    r["cacheScope"] = json!("private");
                }
                r
            }
            "tools/call" => self.call_tool(params)?,
            _ => {
                return Err(RpcError::new(
                    codes::METHOD_NOT_FOUND,
                    format!("method not found: {method}"),
                ))
            }
        };
        if stateless {
            if let Some(o) = result.as_object_mut() {
                o.entry("resultType").or_insert_with(|| json!("complete"));
            }
        }
        Ok(result)
    }

    fn initialize(&mut self, params: &Value) -> Value {
        let requested = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or("");
        let version = if SUPPORTED_VERSIONS.contains(&requested) && requested < STATELESS_VERSION {
            requested
        } else {
            LATEST_HANDSHAKE_VERSION
        };
        self.negotiated = Some(version.to_string());
        json!({
            "protocolVersion": version,
            "capabilities": capabilities(),
            "serverInfo": server_info(),
            "instructions": INSTRUCTIONS,
        })
    }

    fn call_tool(&mut self, params: &Value) -> Result<Value, RpcError> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::new(codes::INVALID_PARAMS, "tools/call needs a tool name"))?;
        let args = match params.get("arguments") {
            None | Some(Value::Null) => Value::Object(Map::new()),
            Some(v @ Value::Object(_)) => v.clone(),
            Some(_) => {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    "arguments must be an object",
                ))
            }
        };
        if !tools::exists(name) {
            return Err(RpcError::new(
                codes::INVALID_PARAMS,
                format!("unknown tool: {name}"),
            ));
        }
        let outcome = {
            let mut store = self.store.lock().unwrap_or_else(|p| p.into_inner());
            // Pick up edits made by the game, the GUI or a text editor.
            match store.reload_if_changed() {
                Ok(_) => match optimizer::call(&self.optimizer, &mut store, name, &args) {
                    Some(r) => r,
                    None => tools::call(&mut store, self.game.as_mut(), name, &args),
                },
                Err(e) => Err(format!("config files could not be reloaded: {e}")),
            }
        };
        Ok(match outcome {
            Ok(value) => tool_result(value, false),
            Err(message) => tool_result(json!({ "error": message }), true),
        })
    }

    /// Serve newline-delimited JSON-RPC from `input` to `output` until EOF.
    pub fn serve<R: BufRead, W: Write>(&mut self, input: R, mut output: W) -> io::Result<()> {
        for line in input.lines() {
            if let Some(reply) = self.handle_line(&line?) {
                output.write_all(reply.as_bytes())?;
                output.write_all(b"\n")?;
                output.flush()?;
            }
        }
        Ok(())
    }

    /// Serve over this process's stdin/stdout until stdin closes.
    pub fn serve_stdio(&mut self) -> io::Result<()> {
        let stdin = io::stdin();
        let stdout = io::stdout();
        self.serve(stdin.lock(), stdout.lock())
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        if self.owns_optimizer {
            // Stop FFmpeg; a finished copy stays for next time.
            self.optimizer.shutdown(std::time::Duration::from_secs(5));
        }
    }
}

/// Validate a request's `_meta` lifecycle fields. Returns true if the request
/// uses the stateless (2026-07-28+) lifecycle.
fn check_request_meta(params: &Value, is_discover: bool) -> Result<bool, RpcError> {
    let meta = params.get("_meta");
    let version = meta
        .and_then(|m| m.get(META_PROTOCOL_VERSION))
        .and_then(Value::as_str);
    if let Some(v) = version {
        if !SUPPORTED_VERSIONS.contains(&v) {
            return Err(RpcError {
                code: codes::UNSUPPORTED_PROTOCOL_VERSION,
                message: "Unsupported protocol version".into(),
                data: Some(json!({ "requested": v, "supported": SUPPORTED_VERSIONS })),
            });
        }
    }
    let stateless = is_discover || version.is_some_and(|v| v >= STATELESS_VERSION);
    if stateless {
        let mut missing = Vec::new();
        if version.is_none() {
            missing.push(META_PROTOCOL_VERSION);
        }
        if !meta
            .and_then(|m| m.get(META_CLIENT_CAPABILITIES))
            .is_some_and(Value::is_object)
        {
            missing.push(META_CLIENT_CAPABILITIES);
        }
        if !missing.is_empty() {
            return Err(RpcError::new(
                codes::INVALID_PARAMS,
                format!(
                    "request _meta is missing or has malformed required fields: {}",
                    missing.join(", ")
                ),
            ));
        }
    }
    Ok(stateless)
}

fn capabilities() -> Value {
    json!({ "tools": { "listChanged": false } })
}

fn server_info() -> Value {
    json!({ "name": "stepcraft-mcp", "title": "StepStream", "version": stepcraft_config::version_label() })
}

fn discover() -> Value {
    let mut meta = Map::new();
    meta.insert(META_SERVER_INFO.into(), server_info());
    json!({
        "supportedVersions": SUPPORTED_VERSIONS,
        "capabilities": capabilities(),
        "instructions": INSTRUCTIONS,
        "ttlMs": 0,
        "cacheScope": "private",
        "_meta": meta,
    })
}

fn tool_result(value: Value, is_error: bool) -> Value {
    let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string());
    let structured = if value.is_object() {
        value
    } else {
        json!({ "result": value })
    };
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": structured,
        "isError": is_error,
    })
}

fn error_response(id: Value, e: &RpcError) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": e.to_json() })
}
