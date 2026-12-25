//! Release versions and the labels people see (docs/SPEC.md "Updates").
//!
//! Releases are labelled `YYYYMMDD_HHMM`, the date and time they were made
//! (America/Edmonton). Cargo only takes `major.minor.patch` without leading
//! zeros, so release `20270105_0907` is crate version `20270105.907.0`. Its
//! git tag is `20270105.0907`: a dot, because the updaters in 0.2.0 and
//! 0.3.0 only read numbers with dots between them.

use std::sync::OnceLock;

/// The first major version that is a date.
const FIRST_DATE: u64 = 20000101;

/// A release version. Sorts by age: every dated release is newer than the
/// numbered ones (0.1.0 to 0.3.0) before them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u64, pub u64, pub u64);

impl Version {
    /// A label (`"20270105_0907"`), tag (`"20270105.0907"`, `"v0.3.0"`) or
    /// crate version (`"20270105.907.0"`); None for pre-releases and
    /// anything else.
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim().trim_start_matches(['v', 'V']);
        if s.is_empty() || s.contains(['-', '+']) {
            return None;
        }
        let mut parts = s.split(['.', '_']);
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next().map_or(Some(0), |p| p.parse().ok())?;
        let patch = parts.next().map_or(Some(0), |p| p.parse().ok())?;
        if parts.next().is_some() {
            return None;
        }
        Some(Version(major, minor, patch))
    }

    /// This build's version.
    pub fn current() -> Version {
        Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version(0, 0, 0))
    }
}

impl std::fmt::Display for Version {
    /// The label: `20270105_0907`, or `0.3.0` for the numbered releases.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match *self {
            Version(date, time, 0) if date >= FIRST_DATE => write!(f, "{date}_{time:04}"),
            Version(major, minor, patch) => write!(f, "{major}.{minor}.{patch}"),
        }
    }
}

/// This build's label, for everything that shows a version.
pub fn version_label() -> &'static str {
    static LABEL: OnceLock<String> = OnceLock::new();
    LABEL.get_or_init(|| Version::current().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_parse_and_order() {
        assert_eq!(Version::parse("v0.2.0"), Some(Version(0, 2, 0)));
        assert_eq!(Version::parse("1.10"), Some(Version(1, 10, 0)));
        assert_eq!(Version::parse("v1.0.0-beta.1"), None);
        assert_eq!(Version::parse("nightly"), None);
        assert_eq!(Version::parse("1.2.3.4"), None);
        assert!(Version(0, 10, 0) > Version(0, 9, 9));
        assert!(Version(1, 0, 0) > Version(0, 99, 99));
    }

    #[test]
    fn dated_releases() {
        let v = Version(20270105, 907, 0);
        // The label, the tag and the crate version are the same release.
        for s in ["20270105_0907", "20270105.0907", "20270105.907.0"] {
            assert_eq!(Version::parse(s), Some(v), "{s}");
        }
        assert_eq!(v.to_string(), "20270105_0907");
        assert_eq!(Version(20270105, 5, 0).to_string(), "20270105_0005");
        assert_eq!(Version(0, 3, 0).to_string(), "0.3.0");
        // Newer than the numbered releases, then by date, then by time.
        assert!(v > Version(0, 3, 0));
        assert!(Version(20270105, 1430, 0) > v);
        assert!(Version(20270106, 5, 0) > Version(20270105, 2359, 0));
        assert_eq!(Version::parse(version_label()), Some(Version::current()));
    }

    /// What the updaters in 0.2.0 and 0.3.0 do with a tag. They have to see
    /// every new release, so tags must keep passing this.
    #[test]
    fn old_updaters_read_the_tag() {
        fn old_parse(s: &str) -> Option<(u64, u64, u64)> {
            let s = s.trim().trim_start_matches(['v', 'V']);
            if s.is_empty() || s.contains(['-', '+']) {
                return None;
            }
            let mut parts = s.split('.');
            let major = parts.next()?.parse().ok()?;
            let minor = parts.next().map_or(Some(0), |p| p.parse().ok())?;
            let patch = parts.next().map_or(Some(0), |p| p.parse().ok())?;
            parts.next().is_none().then_some((major, minor, patch))
        }
        assert_eq!(old_parse("20270105.0907"), Some((20270105, 907, 0)));
        assert!(old_parse("20270105.0907") > old_parse("v0.3.0"));
        // The label itself is lost on them.
        assert_eq!(old_parse("20270105_0907"), None);
    }
}
