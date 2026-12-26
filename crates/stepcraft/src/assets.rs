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
/// The player and profile pickers' face (Barlow Condensed ExtraBold Italic,
/// SIL OFL 1.1, basic Latin and Latin-1), in `brand/fonts`.
pub const DISPLAY_FONT: &str = "BarlowCondensed-ExtraBoldItalic.ttf";
/// The rest of the same face (accented Latin letters beyond Latin-1).
pub const DISPLAY_FONT_EXT: &str = "BarlowCondensed-ExtraBoldItalic-Ext.ttf";
/// The StepStream logo (`brand/out/StepStream-logo.png`, the DesignCraft
/// export): launcher header and the small logo on the other menu screens
/// (see [`crate::logo`]).
pub const LOGO_IMAGE: &str = "StepStream-logo.png";
/// The PactoTech logo (`brand/out/pactotech-logo.png`, a trademark used with
/// permission, not MIT): the "Brought to you by" note on the launcher.
pub const PACTO_LOGO: &str = "pactotech-logo.png";

/// The fit faces (Twemoji, CC BY 4.0; see `assets/fit/CREDITS.md`), in
/// [`stepcraft_gameplay::skill::Fit::ALL`] order, built into the binary.
pub const FIT_FACES: [&[u8]; 5] = [
    include_bytes!("../../../assets/fit/snooze.png"),
    include_bytes!("../../../assets/fit/comfy.png"),
    include_bytes!("../../../assets/fit/solid.png"),
    include_bytes!("../../../assets/fit/spicy.png"),
    include_bytes!("../../../assets/fit/longshot.png"),
];
/// The app icon (`brand/out/icons/StepStream-icon-1024.png`: "STEP" over the
/// pink "stream" in the rounded pink-bordered dark square): the SDL window
/// icon and the Linux shortcut icon.
pub const ICON_IMAGE: &str = "icons/StepStream-icon-1024.png";
/// The same icon as a multi-size Windows icon (16-256 px). `build.rs`
/// embeds it in `stepcraft.exe`; shortcuts fall back to this file when the
/// exe has no icon resource.
pub const ICON_ICO: &str = "icons/StepStream.ico";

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

/// The songs that came with the game: `Songs` beside the program, in the
/// downloads that have them (docs/SPEC.md "Songs in the download").
pub fn included_songs() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()?
        .parent()
        .map(|d| d.join("Songs"))
        .filter(|d| d.is_dir())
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

/// Fallback fonts for scripts Inter doesn't cover, in the order they are
/// tried. All come from the operating system (nothing extra to ship): on
/// Windows its own UI fonts, which are clean sans faces that sit well beside
/// Inter; elsewhere Noto (the usual distro packages) or WenQuanYi. Each is
/// loaded the first time a title needs one of its characters.
pub fn script_fallbacks() -> Vec<stepcraft_render::FallbackSource> {
    let win = |f: &str| PathBuf::from(r"C:\Windows\Fonts").join(f);
    let unix = |f: &str| PathBuf::from(f);
    let cjk_unix = [
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        "/System/Library/Fonts/AppleSDGothicNeo.ttc",
    ];
    let src = |name: &str, ranges: &[(u32, u32)], win_files: &[&str], unix_files: &[&str]| {
        let mut paths: Vec<PathBuf> = Vec::new();
        if cfg!(windows) {
            paths.extend(win_files.iter().map(|f| win(f)));
        } else {
            paths.extend(unix_files.iter().map(|f| unix(f)));
        }
        stepcraft_render::FallbackSource {
            name: name.into(),
            ranges: ranges.to_vec(),
            paths,
            index: 0,
        }
    };
    let hangul = [
        (0x1100, 0x11FF),
        (0x3130, 0x318F),
        (0xA960, 0xA97F),
        (0xAC00, 0xD7FF),
    ];
    // Kana, CJK punctuation, ideographs and full-width forms.
    let cjk = [
        (0x2E80, 0x2FDF),
        (0x3000, 0x30FF),
        (0x31C0, 0x31FF),
        (0x3200, 0x32FF),
        (0x3300, 0x33FF),
        (0x3400, 0x4DBF),
        (0x4E00, 0x9FFF),
        (0xF900, 0xFAFF),
        (0xFE30, 0xFE4F),
        (0xFF00, 0xFFEF),
        (0x20000, 0x2FA1F),
    ];
    vec![
        // Central European letters for the pickers' face; the UI sans has
        // its own.
        stepcraft_render::FallbackSource {
            name: "Barlow Condensed (Latin Extended-A)".into(),
            ranges: vec![(0x0100, 0x017F), (0x0218, 0x021B)],
            paths: find_font(DISPLAY_FONT_EXT).into_iter().collect(),
            index: 0,
        },
        src("Korean", &hangul, &["malgun.ttf", "gulim.ttc"], &cjk_unix),
        src(
            "Japanese",
            &cjk,
            &["YuGothM.ttc", "meiryo.ttc", "msgothic.ttc"],
            &cjk_unix,
        ),
        // Ideographs the Japanese face lacks (simplified Chinese).
        src("Chinese", &cjk, &["msyh.ttc", "simsun.ttc"], &cjk_unix),
        src(
            "Thai",
            &[(0x0E00, 0x0E7F)],
            &["LeelawUI.ttf", "tahoma.ttf"],
            &[
                "/usr/share/fonts/truetype/noto/NotoSansThai-Regular.ttf",
                "/usr/share/fonts/noto/NotoSansThai-Regular.ttf",
            ],
        ),
        src(
            "Indic",
            &[(0x0900, 0x0DFF)],
            &["Nirmala.ttc", "Nirmala.ttf", "mangal.ttf"],
            &[
                "/usr/share/fonts/truetype/noto/NotoSansDevanagari-Regular.ttf",
                "/usr/share/fonts/noto/NotoSansDevanagari-Regular.ttf",
            ],
        ),
        // Arabic, Hebrew, Armenian, Georgian, extra Latin/Cyrillic/Greek.
        src(
            "Other scripts",
            &[
                (0x0080, 0x08FF),
                (0x10A0, 0x10FF),
                (0x1E00, 0x1FFF),
                (0xFB00, 0xFDFF),
                (0xFE70, 0xFEFF),
            ],
            &["segoeui.ttf", "arial.ttf"],
            &[
                "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ],
        ),
        // Symbols, arrows, music notes, emoji (one colour).
        src(
            "Symbols",
            &[(0x2000, 0x2BFF), (0x1F000, 0x1FAFF), (0x2600, 0x27BF)],
            &["seguisym.ttf", "seguiemj.ttf"],
            &[
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
            ],
        ),
    ]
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
        assert!(find_image(PACTO_LOGO).is_some());
        assert!(find_image(ICON_ICO).is_some());
        let cyber = find_noteskin("cyber").expect("assets/noteskins/cyber");
        assert!(cyber.join("CREDITS.md").is_file());
    }
}
