//! Song pack optimizer tools: list packs, start a background job, watch it,
//! cancel it, then use or discard the optimized copy. The job runs in this
//! process ([`stepcraft_pack_optimizer::job::Manager`]); a game embedding
//! the server passes its own manager so the Settings screen shows the same
//! job.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use stepcraft_config::{ConfigStore, OptimizerVideo};
use stepcraft_pack_optimizer::job::{self, Choices, Manager, Status};
use stepcraft_pack_optimizer::VideoMode;

use crate::tools::obj;

/// Names of the optimizer tools (handled here, not in [`crate::tools::call`]).
pub const NAMES: [&str; 6] = [
    "optimizer_packs",
    "optimizer_start",
    "optimizer_status",
    "optimizer_cancel",
    "optimizer_apply",
    "optimizer_discard",
];

pub(crate) fn packs_schema() -> Value {
    obj(
        json!({ "sizes": { "type": "boolean", "description": "Also add each pack's size by kind and the estimate for the default options (reads every file's size; slower)." } }),
        &[],
    )
}

pub(crate) fn start_schema() -> Value {
    obj(
        json!({
            "path": { "type": "string", "description": "The pack: its folder (absolute, or relative to a song folder) or its name as optimizer_packs lists it. Must be inside a configured song folder." },
            "video": { "type": "string", "enum": ["keep", "strip", "h264", "av1"], "description": "keep, strip (a still image replaces each video), h264 (up to 720p; Raspberry Pi 4, TV sticks, any PC) or av1 (up to 1080p, recent PCs). Default settings.optimizer.video." },
            "images_webp": { "type": "boolean", "description": "Images to WebP. Default settings.optimizer.images_webp." },
            "audio_opus": { "type": "boolean", "description": "Audio to Opus with #OFFSET correction. Default settings.optimizer.audio_opus." }
        }),
        &["path"],
    )
}

pub(crate) fn status_schema() -> Value {
    obj(
        json!({ "songs_limit": { "type": "integer", "minimum": 0, "description": "Most recent song folders to include (default 20)." } }),
        &[],
    )
}

pub(crate) fn path_opt_schema() -> Value {
    obj(
        json!({ "path": { "type": "string", "description": "Only needed for a finished copy left by an earlier run (after a restart): the pack, as for optimizer_start." } }),
        &[],
    )
}

fn video_mode(v: OptimizerVideo) -> VideoMode {
    match v {
        OptimizerVideo::Keep => VideoMode::Keep,
        OptimizerVideo::Strip => VideoMode::Strip,
        OptimizerVideo::H264 => VideoMode::H264,
        OptimizerVideo::Av1 => VideoMode::Av1,
    }
}

/// The defaults from `settings.optimizer`.
pub fn default_choices(store: &ConfigStore) -> Choices {
    let o = &store.settings().optimizer;
    Choices {
        video: video_mode(o.video),
        images: o.images_webp,
        audio: o.audio_opus,
    }
}

fn canon(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

/// Finds a pack by folder or name; it must be inside a song root.
fn resolve_pack(store: &ConfigStore, s: &str) -> Result<PathBuf, String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("path is empty".into());
    }
    let roots: Vec<PathBuf> = store.song_roots();
    let p = Path::new(s);
    let mut found = None;
    if p.is_absolute() {
        found = p.is_dir().then(|| p.to_path_buf());
    } else {
        for r in &roots {
            for base in [r.clone(), r.join("Songs"), r.join("AdditionalSongs")] {
                if found.is_none() && base.join(p).is_dir() {
                    found = Some(base.join(p));
                }
            }
        }
        if found.is_none() {
            found = job::list_packs(&roots)
                .into_iter()
                .find(|k| k.name.eq_ignore_ascii_case(s))
                .map(|k| k.path);
        }
    }
    let path = found.ok_or_else(|| format!("no pack folder {s:?} in the song folders"))?;
    let path = canon(&path);
    if !roots.iter().any(|r| path.starts_with(canon(r))) {
        return Err(format!(
            "{} is not inside a song folder (settings.library.song_roots)",
            path.display()
        ));
    }
    Ok(path)
}

fn mb(b: u64) -> String {
    format!("{:.1} MB", b as f64 / 1_048_576.0)
}

fn status_json(s: &Status, songs_limit: usize) -> Value {
    let mut v = serde_json::to_value(s).unwrap_or(Value::Null);
    let n = s.songs.len();
    v["songs"] = json!(s.songs[n.saturating_sub(songs_limit)..]);
    v["songs_total"] = json!(n);
    v["percent_done"] = json!((s.fraction() * 100.0).round());
    if let Some(o) = &s.outcome {
        v["saved_bytes"] = json!(o.saved());
        v["summary"] = json!(format!(
            "{} -> {} (saved {}, {:.0}% smaller)",
            mb(o.bytes_before),
            mb(o.bytes_after),
            mb(o.saved()),
            100.0 * o.saved() as f64 / o.bytes_before.max(1) as f64
        ));
    }
    v["next"] = json!(match s.phase {
        job::Phase::Running => "poll optimizer_status; optimizer_cancel stops it",
        job::Phase::Cancelling => "stopping",
        job::Phase::Finished =>
            "optimizer_apply replaces the pack with the copy (the original is kept as a backup); optimizer_discard deletes the copy",
        _ => "optimizer_start for another pack",
    });
    v
}

/// Runs an optimizer tool. `None` if `name` is not one.
pub fn call(
    manager: &Manager,
    store: &mut ConfigStore,
    name: &str,
    args: &Value,
) -> Option<Result<Value, String>> {
    let err = |e: anyhow::Error| format!("{e:#}");
    let limit = args
        .get("songs_limit")
        .and_then(Value::as_u64)
        .map_or(20, |n| n as usize);
    let path = args.get("path").and_then(Value::as_str);
    Some(match name {
        "optimizer_packs" => {
            let sizes = args.get("sizes").and_then(Value::as_bool) == Some(true);
            let choices = default_choices(store);
            let packs: Vec<Value> = job::list_packs(&store.song_roots())
                .into_iter()
                .map(|p| {
                    let mut v = json!({
                        "name": p.name,
                        "path": p.path.display().to_string(),
                        "root": p.root.display().to_string(),
                        "songs": p.songs,
                        "busy": job::busy(&p.path),
                        "finished_copy_waiting": job::pending(&p.path).is_some(),
                    });
                    if sizes {
                        if let Ok(t) = stepcraft_pack_optimizer::scan(&p.path) {
                            let total: u64 = t.values().map(|x| x.bytes_before).sum();
                            v["bytes"] = json!(total);
                            v["by_kind"] = json!(t);
                            v["estimated_bytes_after"] = json!(job::estimate(&t, &choices));
                        }
                    }
                    v
                })
                .collect();
            Ok(json!({ "packs": packs, "defaults": choices }))
        }
        "optimizer_start" => (|| {
            let pack = resolve_pack(store, path.ok_or("missing string argument \"path\"")?)?;
            let mut c = default_choices(store);
            if let Some(v) = args.get("video").and_then(Value::as_str) {
                c.video =
                    video_mode(OptimizerVideo::parse(v).ok_or_else(|| {
                        format!("video must be keep, strip, h264 or av1, got {v:?}")
                    })?);
            }
            if let Some(b) = args.get("images_webp").and_then(Value::as_bool) {
                c.images = b;
            }
            if let Some(b) = args.get("audio_opus").and_then(Value::as_bool) {
                c.audio = b;
            }
            let estimate = stepcraft_pack_optimizer::scan(&pack).ok().map(|t| {
                json!({
                    "bytes_before": t.values().map(|x| x.bytes_before).sum::<u64>(),
                    "bytes_after_estimate": job::estimate(&t, &c),
                })
            });
            let s = manager.start(&pack, c).map_err(err)?;
            let mut v = status_json(&s, limit);
            v["estimate"] = json!(estimate);
            Ok(v)
        })(),
        "optimizer_status" => Ok(match manager.status() {
            Some(s) => status_json(&s, limit),
            None => json!({ "phase": "idle", "next": "optimizer_packs, then optimizer_start" }),
        }),
        "optimizer_cancel" => manager
            .cancel()
            .map(|s| status_json(&s, limit))
            .map_err(err),
        "optimizer_apply" | "optimizer_discard" => (|| {
            let finished = manager
                .status()
                .is_some_and(|s| s.phase == job::Phase::Finished);
            if !finished {
                if let Some(p) = path {
                    manager.adopt(&resolve_pack(store, p)?).map_err(err)?;
                }
            }
            if name == "optimizer_apply" {
                let s = manager.apply().map_err(err)?;
                // A running game rescans and finds the new files.
                let _ = store.request_rescan();
                Ok(status_json(&s, limit))
            } else {
                manager
                    .discard()
                    .map(|s| status_json(&s, limit))
                    .map_err(err)
            }
        })(),
        _ => return None,
    })
}
