//! The MSD container format shared by `.sm` and `.ssc`: `#TAG:param:param;`.
//!
//! This follows the behavior of StepMania 5's `MsdFile::ReadBuf` (MIT):
//! - `//` starts a comment that runs to the end of the line, anywhere.
//! - `\x` escapes `x` (so `\;`, `\:`, `\#` and `\\` are literal).
//! - `:` separates parameters and `;` ends a value.
//! - A `#` that is the first non-blank character of a line while a value is
//!   still open ends that value (recovers from missing semicolons).
//! - An unterminated value at end of file is kept.

/// One `#TAG:...;` entry. `params[0]` is the tag name exactly as written.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MsdValue {
    pub params: Vec<String>,
}

impl MsdValue {
    /// The tag name, trimmed and upper-cased (tags are case-insensitive).
    pub fn tag(&self) -> String {
        self.params
            .first()
            .map(|t| t.trim().to_ascii_uppercase())
            .unwrap_or_default()
    }

    /// Parameter `i` (1 = first after the tag), or `""` when absent. Not trimmed.
    pub fn param(&self, i: usize) -> &str {
        self.params.get(i).map(String::as_str).unwrap_or("")
    }

    /// All parameters after the tag joined back with `:` (for values such as
    /// titles that may legitimately contain a colon).
    pub fn joined(&self) -> String {
        self.params
            .get(1..)
            .map(|p| p.join(":"))
            .unwrap_or_default()
    }
}

/// Splits MSD text into values. Never fails; junk outside `#...;` is ignored.
/// A leading UTF-8 byte order mark is skipped.
pub fn parse_msd(text: &str) -> Vec<MsdValue> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let buf = text.as_bytes();
    let len = buf.len();
    let mut values: Vec<MsdValue> = Vec::new();
    let mut cur: Vec<u8> = Vec::new();
    // Mirrors SM's `iProcessedLen != -1`: a parameter has been started.
    let mut have_param = false;
    let mut reading = false;
    let mut i = 0;

    fn add_param(values: &mut [MsdValue], cur: &[u8]) {
        if let Some(v) = values.last_mut() {
            v.params.push(String::from_utf8_lossy(cur).into_owned());
        }
    }

    while i < len {
        if i + 1 < len && buf[i] == b'/' && buf[i + 1] == b'/' {
            while i < len && buf[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        if reading && buf[i] == b'#' {
            // Only a '#' that starts a line (after blanks) ends the open value.
            let mut j = cur.len();
            let mut first_on_line = true;
            while j > 0 && cur[j - 1] != b'\r' && cur[j - 1] != b'\n' {
                if cur[j - 1] == b' ' || cur[j - 1] == b'\t' {
                    j -= 1;
                    continue;
                }
                first_on_line = false;
                break;
            }
            if !first_on_line {
                cur.push(buf[i]);
                i += 1;
                continue;
            }
            cur.truncate(j);
            while matches!(cur.last(), Some(b'\r' | b'\n' | b' ' | b'\t')) {
                cur.pop();
            }
            add_param(&mut values, &cur);
            cur.clear();
            reading = false;
        }

        if !reading && buf[i] == b'#' {
            values.push(MsdValue::default());
            reading = true;
        }

        if !reading {
            i += if buf[i] == b'\\' { 2 } else { 1 };
            continue;
        }

        if have_param && (buf[i] == b':' || buf[i] == b';') {
            add_param(&mut values, &cur);
        }

        if buf[i] == b'#' || buf[i] == b':' {
            i += 1;
            cur.clear();
            have_param = true;
            continue;
        }

        if buf[i] == b';' {
            reading = false;
            i += 1;
            continue;
        }

        if buf[i] == b'\\' {
            i += 1;
        }
        if i < len {
            cur.push(buf[i]);
            i += 1;
        }
    }

    if reading {
        add_param(&mut values, &cur);
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_values_and_params() {
        let v = parse_msd("#TITLE:Hello;\n#DISPLAYBPM:100:200;");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].tag(), "TITLE");
        assert_eq!(v[0].param(1), "Hello");
        assert_eq!(v[1].params, vec!["DISPLAYBPM", "100", "200"]);
    }

    #[test]
    fn comments_escapes_and_bom() {
        let v = parse_msd("\u{feff}// header\n#title:A\\;B\\:C; // trailing\n#ARTIST:X;");
        assert_eq!(v[0].tag(), "TITLE");
        assert_eq!(v[0].param(1), "A;B:C");
        assert_eq!(v[1].param(1), "X");
    }

    #[test]
    fn missing_semicolon_recovers_at_line_start() {
        let v = parse_msd("#TITLE:Song\r\n#ARTIST:Me\r\n  #SUBTITLE:a#b;");
        assert_eq!(v.len(), 3);
        assert_eq!(v[0].param(1), "Song");
        assert_eq!(v[1].param(1), "Me");
        assert_eq!(v[2].param(1), "a#b");
    }

    #[test]
    fn multiline_and_unterminated() {
        let v = parse_msd("#NOTES:\n  dance-single:\n  :\n  0000\n,\n1000\n");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].params.len(), 4);
        assert_eq!(v[0].param(3).trim(), "0000\n,\n1000");
    }

    #[test]
    fn junk_outside_values_is_ignored() {
        let v = parse_msd("garbage ; : \\# here\n#A:1;");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].tag(), "A");
    }
}
