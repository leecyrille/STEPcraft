//! Finding fonts and other shipped files without hard-coding an install path.
//!
//! Lookup order for `brand/fonts/<name>`: next to the executable
//! (`<exe dir>/fonts`, `<exe dir>/brand/fonts`), then walking up from the
//! executable (so `target/debug/stepcraft` finds the repo's `brand/fonts`),
//! then the repo this binary was built from. Only OFL fonts from `brand/fonts`
//! are shipped; the OS sans is only a fallback (never bundled).

use std::path::{Path, PathBuf};

/// Heading font (SIL OFL), shipped in `brand/fonts`.
pub const HEADING_FONT: &str = "TitanOne-Regular.ttf";
/// The UI sans (Inter, SIL OFL 1.1, Latin / Greek / Cyrillic subset) in
/// the weights the screens use, in `brand/fonts`: 400, 500, 600, 700, 800, 900.
pub const UI_FONTS: [&str; 6] = [
    "Inter-Regular.otf",
    "Inter-Medium.otf",
    "Inter-SemiBold.otf",
    "Inter-Bold.otf",
    "Inter-ExtraBold.otf",
    "Inter-Black.otf",
];
/// The STEPcraft logo (`brand/out/STEPcraft-logo.png`, the DesignCraft
/// export): launcher header and the small logo on the other menu screens
/// (see [`crate::logo`]).
pub const LOGO_IMAGE: &str = "STEPcraft-logo.png";
/// The app icon (`brand/out/icons/STEPcraft-icon-1024.png`: "STEP" over the
/// pink "craft" in the rounded pink-bordered dark square): the SDL window
/// icon and the Linux shortcut icon.
pub const ICON_IMAGE: &str = "icons/STEPcraft-icon-1024.png";
/// The same icon as a multi-size Windows icon (16-256 px). `build.rs`
/// embeds it in `stepcraft.exe`; shortcuts fall back to this file when the
/// exe has no icon resource.
pub const ICON_ICO: &str = "icons/STEPcraft.ico";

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

/// Candidate directories for brand images (`brand/out`; `<exe dir>/images`
/// in a packaged build).
pub fn image_dirs() -> Vec<PathBuf> {
    font_dirs()
        .into_iter()
        .filter_map(|d| {
            // `<x>/fonts` -> `<x>/images`; `<x>/brand/fonts` -> `<x>/brand/out`.
            let parent = d.parent()?.to_path_buf();
            Some(if parent.ends_with("brand") {
                parent.join("out")
            } else {
                parent.join("images")
            })
        })
        .collect()
}

/// Candidate `assets` directories (note skins), most specific first: see
/// [`stepcraft_config::assets::asset_dirs`].
pub fn asset_dirs() -> Vec<PathBuf> {
    stepcraft_config::assets::asset_dirs()
}

/// The folder of a bundled note skin (`assets/noteskins/<name>`), if found.
pub fn find_noteskin(name: &str) -> Option<PathBuf> {
    asset_dirs()
        .into_iter()
        .map(|d| d.join("noteskins").join(name))
        .find(|p| p.join("metrics.ini").is_file())
}

/// First existing `name` in [`image_dirs`].
pub fn find_image(name: &str) -> Option<PathBuf> {
    image_dirs()
        .into_iter()
        .map(|d| d.join(name))
        .find(|p| p.is_file())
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
        for f in UI_FONTS {
            assert!(find_font(f).is_some(), "{f}");
        }
        assert!(find_image(LOGO_IMAGE).is_some());
        assert!(find_image(ICON_IMAGE).is_some());
        assert!(find_image(ICON_ICO).is_some());
        let cyber = find_noteskin("cyber").expect("assets/noteskins/cyber");
        assert!(cyber.join("CREDITS.md").is_file());
    }
}
