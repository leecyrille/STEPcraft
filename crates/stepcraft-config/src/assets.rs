//! Drop-in theme parts: note skins, judgment graphics, fonts and
//! backgrounds the player adds next to the config, plus the bundled
//! `assets/` folder.
//!
//! Layout (all optional, under the config directory):
//!
//! | folder | contents |
//! |---|---|
//! | `NoteSkins/dance/<name>/` | StepMania 5 / ITGmania / OutFox dance note skins |
//! | `Judgments/` | judgment sprite sheets, `Name 1x6.png` or `Name 2x6.png` (rows W1..W5, Miss; 2 columns = early / late) |
//! | `Fonts/` | `.ttf` / `.otf` fonts for `settings.theme.fonts.*` |
//! | `Backgrounds/` | images shown when a song has no background |
//!
//! `settings.library.noteskin_dirs` adds more note skin folders, e.g. an
//! ITGmania install's `NoteSkins` folder (its `dance` subfolder is used).
//! Nothing here is ever copied into the repository or a bundle.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// Note skins drawn by StepStream itself (no folder).
pub const PROCEDURAL_SKINS: [(&str, &str); 2] = [
    ("flat", "Flat (StepStream, outlined)"),
    ("classic", "Classic (StepStream, gradient)"),
];

/// The default note skin.
pub const DEFAULT_SKIN: &str = "cyber";

/// Where a note skin comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SkinSource {
    /// Drawn by StepStream (flat, classic).
    Builtin,
    /// Shipped in `assets/noteskins` (cyber).
    Bundled,
    /// `<config>/NoteSkins/dance`.
    User,
    /// A folder from `settings.library.noteskin_dirs`.
    Folder,
}

/// One note skin that can be picked.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SkinInfo {
    /// The name `settings.gameplay.noteskin` takes.
    pub name: String,
    /// Shown in menus.
    pub label: String,
    /// Where it comes from.
    pub source: SkinSource,
    /// Its folder (none for the procedural skins).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
}

/// Candidate `assets` directories, most specific first: `<exe dir>/assets`,
/// then `assets` walking up from the executable (so `target/release/x`
/// finds the repo's), then the repo this was built from.
pub fn asset_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        dirs.push(exe_dir.join("assets"));
        let mut up = exe_dir.parent();
        for _ in 0..4 {
            let Some(d) = up else { break };
            dirs.push(d.join("assets"));
            up = d.parent();
        }
    }
    dirs.push(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("assets"),
    );
    dirs
}

/// The first `assets/noteskins` folder that exists.
pub fn bundled_skins_root() -> Option<PathBuf> {
    asset_dirs()
        .into_iter()
        .map(|d| d.join("noteskins"))
        .find(|p| p.join(DEFAULT_SKIN).join("metrics.ini").is_file())
}

/// A user folder under the config directory (`NoteSkins/dance`,
/// `Judgments`, `Fonts`, `Backgrounds`).
pub fn user_dir(config_dir: &Path, which: &str) -> PathBuf {
    if which.eq_ignore_ascii_case("NoteSkins") {
        config_dir.join("NoteSkins").join("dance")
    } else {
        config_dir.join(which)
    }
}

/// A folder from `noteskin_dirs` as a folder of dance skins: `X/NoteSkins`
/// → `X/NoteSkins/dance`; a game install `X` → `X/NoteSkins/dance`; a
/// folder of skins as is. Relative paths resolve against the config dir.
pub fn skin_root(config_dir: &Path, entry: &str) -> PathBuf {
    let p = config_dir.join(entry.trim());
    for c in [p.join("NoteSkins").join("dance"), p.join("dance")] {
        if c.is_dir() {
            return c;
        }
    }
    p
}

/// Folders of dance skins to search, in order: the user folder, then
/// `noteskin_dirs`.
pub fn skin_roots(config_dir: &Path, extra: &[String]) -> Vec<PathBuf> {
    let mut v = vec![user_dir(config_dir, "NoteSkins")];
    v.extend(extra.iter().map(|e| skin_root(config_dir, e)));
    v
}

/// Whether a folder looks like a StepMania note skin.
pub fn is_skin_dir(dir: &Path) -> bool {
    ["metrics.ini", "NoteSkin.lua"].iter().any(|f| {
        std::fs::read_dir(dir).ok().is_some_and(|rd| {
            rd.flatten()
                .any(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(f))
        })
    })
}

fn sorted_dirs(root: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir())
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
    v
}

/// Every note skin: the procedural ones, the bundled ones, then the user
/// folder and `noteskin_dirs`. A name seen twice keeps its first entry;
/// `common` (a fallback, not a skin to play) is left out.
pub fn list_skins(config_dir: &Path, extra: &[String]) -> Vec<SkinInfo> {
    let mut out: Vec<SkinInfo> = PROCEDURAL_SKINS
        .iter()
        .map(|(n, l)| SkinInfo {
            name: (*n).to_string(),
            label: (*l).to_string(),
            source: SkinSource::Builtin,
            path: None,
        })
        .collect();
    let mut roots: Vec<(PathBuf, SkinSource)> = Vec::new();
    if let Some(b) = bundled_skins_root() {
        roots.push((b, SkinSource::Bundled));
    }
    for (i, r) in skin_roots(config_dir, extra).into_iter().enumerate() {
        roots.push((
            r,
            if i == 0 {
                SkinSource::User
            } else {
                SkinSource::Folder
            },
        ));
    }
    for (root, source) in roots {
        for dir in sorted_dirs(&root) {
            let name = dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if name.eq_ignore_ascii_case("common") || name.starts_with('.') || !is_skin_dir(&dir) {
                continue;
            }
            if out.iter().any(|s| s.name.eq_ignore_ascii_case(&name)) {
                continue;
            }
            let label = match (source, name.as_str()) {
                (SkinSource::Bundled, "cyber") => "Cyber (by LightningXCE)".to_string(),
                (SkinSource::Bundled, _) => name.clone(),
                _ => name.clone(),
            };
            out.push(SkinInfo {
                name,
                label,
                source,
                path: Some(dir),
            });
        }
    }
    out
}

/// A skin by name (any letter case). `cel`, the default before Cyber
/// replaced it, reads as the default skin.
pub fn find_skin(config_dir: &Path, extra: &[String], name: &str) -> Option<SkinInfo> {
    let name = if name.trim().eq_ignore_ascii_case("cel") {
        DEFAULT_SKIN
    } else {
        name.trim()
    };
    list_skins(config_dir, extra)
        .into_iter()
        .find(|s| s.name.eq_ignore_ascii_case(name))
}

fn files_with(dir: &Path, exts: &[&str]) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension()
                            .is_some_and(|x| exts.iter().any(|e| x.eq_ignore_ascii_case(e)))
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Judgment sheets in `<config>/Judgments`: `(name, file)`, the name being
/// the file stem without size hints (`Love 2x6 (doubleres).png` → `Love`).
pub fn list_judgments(config_dir: &Path) -> Vec<(String, PathBuf)> {
    files_with(&user_dir(config_dir, "Judgments"), &["png"])
        .into_iter()
        .map(|p| (judgment_name(&p), p))
        .collect()
}

/// The display name of a judgment sheet file.
pub fn judgment_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut words: Vec<&str> = stem.split_whitespace().collect();
    while let Some(w) = words.last() {
        let grid = w
            .split_once(['x', 'X'])
            .is_some_and(|(a, b)| a.parse::<u32>().is_ok() && b.parse::<u32>().is_ok());
        if grid || w.starts_with('(') || w.ends_with(')') {
            words.pop();
        } else {
            break;
        }
    }
    if words.is_empty() {
        stem
    } else {
        words.join(" ")
    }
}

/// Fonts in `<config>/Fonts`: file names (what `settings.theme.fonts.*` take).
pub fn list_fonts(config_dir: &Path) -> Vec<String> {
    files_with(&user_dir(config_dir, "Fonts"), &["ttf", "otf"])
        .into_iter()
        .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect()
}

/// Images in `<config>/Backgrounds`.
pub fn list_backgrounds(config_dir: &Path) -> Vec<PathBuf> {
    files_with(
        &user_dir(config_dir, "Backgrounds"),
        &["png", "jpg", "jpeg", "webp", "bmp", "gif"],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_bundled_user_and_folder_skins() {
        let dir = tempfile::tempdir().unwrap();
        let user = user_dir(dir.path(), "NoteSkins");
        std::fs::create_dir_all(user.join("Mine")).unwrap();
        std::fs::write(user.join("Mine").join("metrics.ini"), "").unwrap();
        std::fs::create_dir_all(user.join("not a skin")).unwrap();
        // An "ITGmania install" with NoteSkins/dance and NoteSkins/common.
        let itg = dir.path().join("itg");
        for s in ["dance/cyber", "dance/Metal", "common/common"] {
            let d = itg.join("NoteSkins").join(s);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("metrics.ini"), "").unwrap();
        }
        let list = list_skins(dir.path(), &["itg".into()]);
        let names: Vec<&str> = list.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["flat", "classic", "cyber", "Mine", "Metal"]);
        assert_eq!(list[2].source, SkinSource::Bundled);
        assert_eq!(list[3].source, SkinSource::User);
        assert_eq!(list[4].source, SkinSource::Folder);
        assert_eq!(
            find_skin(dir.path(), &["itg".into()], "metal")
                .unwrap()
                .name,
            "Metal"
        );
        assert_eq!(find_skin(dir.path(), &[], "cel").unwrap().name, "cyber");
        assert!(find_skin(dir.path(), &[], "Metal").is_none());
    }

    #[test]
    fn user_parts() {
        let dir = tempfile::tempdir().unwrap();
        let j = user_dir(dir.path(), "Judgments");
        std::fs::create_dir_all(&j).unwrap();
        std::fs::write(j.join("Love 2x6 (doubleres).png"), "").unwrap();
        std::fs::write(j.join("readme.txt"), "").unwrap();
        let list = list_judgments(dir.path());
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].0, "Love");
        let f = user_dir(dir.path(), "Fonts");
        std::fs::create_dir_all(&f).unwrap();
        std::fs::write(f.join("Wendy.ttf"), "").unwrap();
        std::fs::write(f.join("x.OTF"), "").unwrap();
        assert_eq!(list_fonts(dir.path()), ["Wendy.ttf", "x.OTF"]);
        assert!(list_backgrounds(dir.path()).is_empty());
    }
}
