//! `stepcraft-mcp`: StepStream's MCP server over stdio.
//!
//! ```text
//! stepcraft-mcp [--config-dir <path>]
//! ```
//! Without `--config-dir`, uses `$STEPCRAFT_HOME` or the OS config directory.

#![forbid(unsafe_code)]

use std::path::PathBuf;

use anyhow::{bail, Context};
use stepcraft_config::ConfigStore;
use stepcraft_mcp::McpServer;

const USAGE: &str = "usage: stepcraft-mcp [--config-dir <path>]\n\n\
StepStream MCP server (JSON-RPC over stdin/stdout).\n\
Config dir defaults to $STEPCRAFT_HOME or the OS config directory.";

fn main() -> anyhow::Result<()> {
    let mut dir: Option<PathBuf> = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--config-dir") => {
                dir = Some(args.next().context("--config-dir needs a path")?.into())
            }
            Some(s) if s.starts_with("--config-dir=") => {
                dir = Some(s["--config-dir=".len()..].into())
            }
            Some("-h" | "--help") => {
                println!("{USAGE}");
                return Ok(());
            }
            Some("-V" | "--version") => {
                println!("stepcraft-mcp {}", stepcraft_config::version_label());
                return Ok(());
            }
            _ => bail!("unexpected argument {a:?}\n\n{USAGE}"),
        }
    }
    let store = match dir {
        Some(d) => {
            ConfigStore::open(&d).with_context(|| format!("opening config in {}", d.display()))?
        }
        None => ConfigStore::open_default().context("opening config")?,
    };
    eprintln!(
        "stepcraft-mcp {}: config in {}",
        stepcraft_config::version_label(),
        store.dir().display()
    );
    McpServer::new(store).serve_stdio().context("stdio")?;
    Ok(())
}
