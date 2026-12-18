//! Rewriting `.sm` and `.ssc` files after their media has been converted.
//!
//! Only the values that change are touched: everything else, including
//! comments, line endings and non-UTF-8 text, is copied byte for byte.

/// A `#NAME:value;` tag as byte ranges into the file.
#[derive(Debug, Clone)]
pub struct Tag {
    pub name: std::ops::Range<usize>,
    pub value: std::ops::Range<usize>,
}

/// Splits MSD text into tags, the way StepMania reads it: `//` comments are
/// ignored, `\` escapes the next character, and a value missing its `;` ends
/// at the next line that starts with `#`.
pub fn tags(data: &[u8]) -> Vec<Tag> {
    let mut out = Vec::new();
    let mut i = 0;
    let n = data.len();
    let skip_comment = |mut i: usize| {
        while i < n && data[i] != b'\n' {
            i += 1;
        }
        i
    };
    while i < n {
        match data[i] {
            b'/' if data.get(i + 1) == Some(&b'/') => i = skip_comment(i),
            b'#' => {
                let name_start = i + 1;
                let mut j = name_start;
                while j < n && !matches!(data[j], b':' | b';' | b'\n' | b'#') {
                    j += 1;
                }
                if j >= n || data[j] != b':' {
                    i = j.max(i + 1);
                    continue;
                }
                let name = name_start..j;
                let value_start = j + 1;
                let mut k = value_start;
                let mut value_end = None;
                while k < n {
                    match data[k] {
                        b'\\' => k += 2,
                        b'/' if data.get(k + 1) == Some(&b'/') => k = skip_comment(k),
                        b';' => {
                            value_end = Some(k);
                            break;
                        }
                        b'\n' => {
                            let mut m = k + 1;
                            while m < n && matches!(data[m], b' ' | b'\t' | b'\r') {
                                m += 1;
                            }
                            if m < n && data[m] == b'#' {
                                value_end = Some(k);
                                break;
                            }
                            k += 1;
                        }
                        _ => k += 1,
                    }
                }
                let end = value_end.unwrap_or(n).min(n);
                out.push(Tag {
                    name,
                    value: value_start..end,
                });
                i = end + 1;
            }
            _ => i += 1,
        }
    }
    out
}

/// What happened to a file that a simfile refers to.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// Converted; the new file name (no directory).
    Renamed(String),
    /// Removed (stripped video). `still` is an image made from it, if any.
    Removed { still: Option<String> },
}

/// Tags whose whole value is one file reference.
const FILE_TAGS: &[&str] = &[
    "MUSIC",
    "BANNER",
    "BACKGROUND",
    "CDTITLE",
    "JACKET",
    "CDIMAGE",
    "DISCIMAGE",
    "PREVIEWVID",
    "PREVIEW",
    "INSTRUMENTTRACK",
];

/// Tags holding comma-separated `beat=file=...` lists.
const LIST_TAGS: &[&str] = &[
    "BGCHANGES",
    "BGCHANGES1",
    "BGCHANGES2",
    "FGCHANGES",
    "ANIMATIONS",
];

#[derive(Debug, Default, Clone, PartialEq, serde::Serialize)]
pub struct RewriteStats {
    pub references_updated: usize,
    pub references_removed: usize,
    pub offsets_adjusted: usize,
}

/// Replaces the file-name part of a reference, keeping any folder prefix
/// exactly as the author wrote it.
fn with_name(reference: &str, name: &str) -> String {
    match reference.rfind(['/', '\\']) {
        Some(p) => format!("{}{}", &reference[..=p], name),
        None => name.to_string(),
    }
}

/// Formats an offset with enough digits for sub-millisecond precision and
/// no trailing zeros.
pub fn format_offset(v: f64) -> String {
    let mut s = format!("{v:.6}");
    let dot = s.find('.').expect("fixed-point format has a dot");
    while s.ends_with('0') && s.len() - dot - 1 > 3 {
        s.pop();
    }
    if s == "-0.000" {
        s = "0.000".into();
    }
    s
}

/// Rewrites file references with `lookup` and moves every `#OFFSET` so the
/// notes stay on the music after it plays `music_lag_s` seconds later.
pub fn rewrite(
    data: &[u8],
    lookup: &dyn Fn(&str) -> Option<Change>,
    music_lag_s: Option<f64>,
) -> (Vec<u8>, RewriteStats) {
    let mut edits: Vec<(std::ops::Range<usize>, Vec<u8>)> = Vec::new();
    let mut stats = RewriteStats::default();
    for tag in tags(data) {
        let name = String::from_utf8_lossy(&data[tag.name.clone()]).to_ascii_uppercase();
        let raw = &data[tag.value.clone()];
        let Ok(value) = std::str::from_utf8(raw) else {
            continue;
        };
        if FILE_TAGS.contains(&name.as_str()) {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                continue;
            }
            let new = match lookup(trimmed) {
                Some(Change::Renamed(n)) => {
                    stats.references_updated += 1;
                    with_name(trimmed, &n)
                }
                Some(Change::Removed { still: Some(s) }) if name != "PREVIEWVID" => {
                    stats.references_updated += 1;
                    with_name(trimmed, &s)
                }
                Some(Change::Removed { .. }) => {
                    stats.references_removed += 1;
                    String::new()
                }
                None => continue,
            };
            edits.push((tag.value.clone(), new.into_bytes()));
        } else if LIST_TAGS.contains(&name.as_str()) {
            let mut changed = false;
            let mut entries: Vec<String> = Vec::new();
            for entry in value.split(',') {
                let mut fields: Vec<String> = entry.split('=').map(str::to_string).collect();
                let mut keep = true;
                for (i, field) in fields.iter_mut().enumerate().skip(1) {
                    let t = field.trim();
                    if t.is_empty() {
                        continue;
                    }
                    match lookup(t) {
                        Some(Change::Renamed(n)) | Some(Change::Removed { still: Some(n) }) => {
                            *field = field.replacen(t, &with_name(t, &n), 1);
                            stats.references_updated += 1;
                            changed = true;
                        }
                        Some(Change::Removed { still: None }) => {
                            stats.references_removed += 1;
                            changed = true;
                            if i == 1 {
                                keep = false;
                            } else {
                                *field = field.replacen(t, "", 1);
                            }
                        }
                        None => {}
                    }
                }
                if keep {
                    entries.push(fields.join("="));
                }
            }
            if changed {
                edits.push((tag.value.clone(), entries.join(",").into_bytes()));
            }
        } else if name == "OFFSET" {
            let Some(lag) = music_lag_s else { continue };
            let Ok(old) = value.trim().parse::<f64>() else {
                continue;
            };
            // Beat 0 plays at -OFFSET seconds. If the music now plays `lag`
            // later, beat 0 must too.
            let new = format_offset(old - lag);
            let lead = &value[..value.len() - value.trim_start().len()];
            let tail = &value[value.trim_end().len()..];
            edits.push((tag.value.clone(), format!("{lead}{new}{tail}").into_bytes()));
            stats.offsets_adjusted += 1;
        }
    }
    edits.sort_by_key(|e| e.0.start);
    let mut out = Vec::with_capacity(data.len());
    let mut pos = 0;
    for (range, bytes) in edits {
        out.extend_from_slice(&data[pos..range.start]);
        out.extend_from_slice(&bytes);
        pos = range.end;
    }
    out.extend_from_slice(&data[pos..]);
    (out, stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SSC: &str = "#VERSION:0.83;\r\n#TITLE:Test; // comment ; here\r\n#MUSIC:song.mp3;\r\n\
#BANNER:bn.PNG;\r\n#BACKGROUND:../Movies/bg.avi;\r\n#OFFSET:-0.012;\r\n\
#BGCHANGES:0.000=bg.avi=1.000=0=0=1,\r\n64.000=other.png=1.000=0=0=1,\r\n99.000=keep.lua=1=0=0=1;\r\n\
#NOTEDATA:;\r\n#OFFSET:0.1;\r\n#NOTES:\r\n0000\r\n// measure 1; with semicolon\r\n1000\r\n;\r\n";

    fn lookup(r: &str) -> Option<Change> {
        match r.to_ascii_lowercase().rsplit(['/', '\\']).next().unwrap() {
            "song.mp3" => Some(Change::Renamed("song.opus".into())),
            "bn.png" => Some(Change::Renamed("bn.webp".into())),
            "other.png" => Some(Change::Renamed("other.webp".into())),
            "bg.avi" => Some(Change::Removed { still: None }),
            _ => None,
        }
    }

    #[test]
    fn parses_tags_with_comments() {
        let names: Vec<String> = tags(SSC.as_bytes())
            .iter()
            .map(|t| String::from_utf8_lossy(&SSC.as_bytes()[t.name.clone()]).into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "VERSION",
                "TITLE",
                "MUSIC",
                "BANNER",
                "BACKGROUND",
                "OFFSET",
                "BGCHANGES",
                "NOTEDATA",
                "OFFSET",
                "NOTES"
            ]
        );
    }

    #[test]
    fn rewrites_references_and_offsets() {
        let (out, stats) = rewrite(SSC.as_bytes(), &lookup, Some(-0.025));
        let out = String::from_utf8(out).unwrap();
        assert!(out.contains("#MUSIC:song.opus;"));
        assert!(out.contains("#BANNER:bn.webp;"));
        assert!(out.contains("#BACKGROUND:;"));
        assert!(out.contains("#OFFSET:0.013;"));
        assert!(out.contains("#OFFSET:0.125;"));
        assert!(out
            .contains("#BGCHANGES:\r\n64.000=other.webp=1.000=0=0=1,\r\n99.000=keep.lua=1=0=0=1;"));
        assert!(out.contains("// comment ; here"));
        assert!(out.contains("// measure 1; with semicolon\r\n1000"));
        assert_eq!(
            stats,
            RewriteStats {
                references_updated: 3,
                references_removed: 2,
                offsets_adjusted: 2
            }
        );
    }

    #[test]
    fn untouched_without_changes() {
        let (out, stats) = rewrite(SSC.as_bytes(), &|_| None, None);
        assert_eq!(out, SSC.as_bytes());
        assert_eq!(stats, RewriteStats::default());
    }

    #[test]
    fn missing_semicolon_ends_at_next_tag() {
        let t = b"#MUSIC:a.mp3\n#OFFSET:0;";
        let (out, _) = rewrite(t, &|_| Some(Change::Renamed("a.opus".into())), None);
        assert_eq!(out, b"#MUSIC:a.opus\n#OFFSET:0;");
    }

    #[test]
    fn offset_format() {
        assert_eq!(format_offset(0.0), "0.000");
        assert_eq!(format_offset(-0.0000001), "0.000");
        assert_eq!(format_offset(0.1), "0.100");
        assert_eq!(format_offset(-0.0371234), "-0.037123");
        assert_eq!(format_offset(1.5), "1.500");
    }
}
