//! Speed mods: `xN` multipliers (0.25 steps) and `CN` constant speed.

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A scroll speed mod, written `"1X"`, `"1.5X"` or `"C450"` in config files.
///
/// Parsing also accepts lowercase and the `x1.5` prefix form.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SpeedMod {
    /// BPM-relative multiplier, a multiple of 0.25 in `0.25..=20`.
    X(f32),
    /// Constant speed in on-screen BPM (`1..=2000`); ignores BPM changes.
    C(u32),
}

impl SpeedMod {
    /// Largest accepted multiplier.
    pub const MAX_X: f32 = 20.0;
    /// Largest accepted constant speed.
    pub const MAX_C: u32 = 2000;
}

impl fmt::Display for SpeedMod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SpeedMod::X(x) => write!(f, "{x}X"),
            SpeedMod::C(c) => write!(f, "C{c}"),
        }
    }
}

impl FromStr for SpeedMod {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let t = s.trim();
        let bad = || {
            format!("invalid speed mod {s:?}: use xN in 0.25 steps (e.g. \"1.5X\") or CN (e.g. \"C450\")")
        };
        if let Some(n) = t.strip_prefix(['C', 'c']) {
            let c: u32 = n.parse().map_err(|_| bad())?;
            if c == 0 || c > Self::MAX_C {
                return Err(format!(
                    "constant speed must be 1..={}, got {c}",
                    Self::MAX_C
                ));
            }
            return Ok(SpeedMod::C(c));
        }
        let n = t
            .strip_suffix(['X', 'x'])
            .or_else(|| t.strip_prefix(['X', 'x']))
            .ok_or_else(bad)?;
        let x: f32 = n.parse().map_err(|_| bad())?;
        if !(0.25..=Self::MAX_X).contains(&x) || (x * 4.0).fract() != 0.0 {
            return Err(format!(
                "multiplier must be a multiple of 0.25 in 0.25..={}, got {x}",
                Self::MAX_X
            ));
        }
        Ok(SpeedMod::X(x))
    }
}

impl Serialize for SpeedMod {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for SpeedMod {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

impl JsonSchema for SpeedMod {
    fn schema_name() -> String {
        "SpeedMod".into()
    }

    fn json_schema(_: &mut schemars::gen::SchemaGenerator) -> schemars::schema::Schema {
        let mut s = schemars::schema::SchemaObject {
            instance_type: Some(schemars::schema::InstanceType::String.into()),
            ..Default::default()
        };
        s.string().pattern = Some(r"^([Cc][0-9]+|[Xx]?[0-9]+(\.[0-9]+)?[Xx]?)$".into());
        s.metadata().description = Some(
            "Speed mod: xN multiplier in 0.25 steps (\"1.5X\") or constant speed CN (\"C450\")"
                .into(),
        );
        s.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_displays() {
        assert_eq!("C450".parse(), Ok(SpeedMod::C(450)));
        assert_eq!("c150".parse(), Ok(SpeedMod::C(150)));
        assert_eq!("1X".parse(), Ok(SpeedMod::X(1.0)));
        assert_eq!("x1.5".parse(), Ok(SpeedMod::X(1.5)));
        assert_eq!(SpeedMod::X(1.0).to_string(), "1X");
        assert_eq!(SpeedMod::X(2.25).to_string(), "2.25X");
        assert_eq!(SpeedMod::C(450).to_string(), "C450");
        assert!("1.3X".parse::<SpeedMod>().is_err());
        assert!("C0".parse::<SpeedMod>().is_err());
        assert!("fast".parse::<SpeedMod>().is_err());
        assert!("X".parse::<SpeedMod>().is_err());
    }
}
