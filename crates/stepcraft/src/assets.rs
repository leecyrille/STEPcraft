//! Finding fonts and other shipped files without hard-coding an install path.
//!
//! Lookup order for `brand/fonts/<name>`: next to the executable
//! (`<exe dir>/fonts`, `<exe dir>/brand/fonts`), then walking up from the
//! executable (so `target/debug/stepcraft` finds the repo's `brand/fonts`),
//! then the repo this binary was built from. Only OFL fonts from `brand/fonts`
//! are shipped; the body font may come from the OS (never bundled).

use std::path::{Path, PathBuf};

/// Heading font (SIL OFL), shipped in `brand/fonts`.
pub const HEADING_FONT: &str = "TitanOne-Regular.ttf";

/// Candidate directories that may hold shipped fonts, most specific first.
pub fn font_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        dirs.push(exe_dir.join("fonts"));
        dirs.push(exe_dir.join("brand").join("fonts"));
        let mut up = exe_dir.parent();
        for _ in 0..4 {
            let Some(d) = up else { break };
            dirs.push(d.join("brand").join("fonts"));
            up = d.parent();
        }
    }
    dirs.push(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("brand")
            .join("fonts"),
    );
    dirs
}

/// First existing `name` in [`font_dirs`].
pub fn find_font(name: &str) -> Option<PathBuf> {
    font_dirs()
        .into_iter()
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// A clean sans-serif body font from the operating system, if one is
/// installed. Loaded at runtime only, never redistributed.
pub fn system_body_font() -> Option<PathBuf> {
    let candidates: &[&str] = if cfg!(windows) {
        &[
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\arial.ttf",
        ]
    } else if cfg!(target_os = "macos") {
        &[
            "/System/Library/Fonts/Supplemental/Arial.ttf",
            "/Library/Fonts/Arial.ttf",
        ]
    } else {
        &[
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        ]
    };
    candidates.iter().map(PathBuf::from).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heading_font_found_in_repo() {
        let p = find_font(HEADING_FONT).expect("brand/fonts/TitanOne-Regular.ttf");
        assert!(p.ends_with(HEADING_FONT));
    }
}
