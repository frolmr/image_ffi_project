//! Minimal text parameter format shared by all plugins.
//!
//! A parameter file contains `key=value` pairs separated by commas,
//! semicolons, or newlines. Whitespace around keys and values is trimmed,
//! `#` starts a comment, empty entries are ignored, and unknown keys are
//! kept but silently ignored by plugins that do not query them.
//!
//! Example:
//!
//! ```text
//! horizontal=true,vertical=false
//! ```

use std::collections::HashMap;
use std::fmt;

/// A parsed set of plugin parameters.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Params {
    entries: HashMap<String, String>,
}

/// Error produced while parsing parameters or converting their values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamError {
    /// An entry does not have the `key=value` shape or has an empty key.
    MalformedEntry { entry: String },

    /// A requested key exists, but its value cannot be converted.
    InvalidValue {
        key: String,
        value: String,
        expected: &'static str,
    },
}

impl Params {
    /// Parses the parameter text.
    ///
    /// Empty input is valid and yields an empty set, which lets plugins apply
    /// their defaults. Duplicate keys are allowed; the last value wins.
    pub fn parse(input: &str) -> Result<Self, ParamError> {
        let mut entries = HashMap::new();

        for line in input.lines() {
            // Everything after `#` is a comment.
            let line = line.split('#').next().unwrap_or("");

            for entry in line.split([',', ';']) {
                let entry = entry.trim();
                if entry.is_empty() {
                    continue;
                }

                let Some((key, value)) = entry.split_once('=') else {
                    return Err(ParamError::MalformedEntry {
                        entry: entry.to_owned(),
                    });
                };

                let key = key.trim();
                if key.is_empty() {
                    return Err(ParamError::MalformedEntry {
                        entry: entry.to_owned(),
                    });
                }

                entries.insert(key.to_owned(), value.trim().to_owned());
            }
        }

        Ok(Self { entries })
    }

    /// Returns the raw value for `key`, if present.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    /// Returns the boolean value for `key`, or `default` when the key is absent.
    ///
    /// Only lowercase `true` and `false` are accepted; any other value is an error.
    pub fn get_bool(&self, key: &str, default: bool) -> Result<bool, ParamError> {
        let Some(value) = self.get(key) else {
            return Ok(default);
        };

        match value {
            "true" => Ok(true),
            "false" => Ok(false),
            _ => Err(ParamError::invalid_value(key, value, "`true` or `false`")),
        }
    }

    /// Returns the `u32` value for `key`, or `default` when the key is absent.
    pub fn get_u32(&self, key: &str, default: u32) -> Result<u32, ParamError> {
        let Some(value) = self.get(key) else {
            return Ok(default);
        };

        value
            .parse()
            .map_err(|_| ParamError::invalid_value(key, value, "an unsigned 32-bit integer"))
    }
}

impl ParamError {
    fn invalid_value(key: &str, value: &str, expected: &'static str) -> Self {
        Self::InvalidValue {
            key: key.to_owned(),
            value: value.to_owned(),
            expected,
        }
    }
}

impl fmt::Display for ParamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedEntry { entry } => {
                write!(
                    f,
                    "malformed parameter entry `{entry}` (expected `key=value`)"
                )
            }
            Self::InvalidValue {
                key,
                value,
                expected,
            } => write!(
                f,
                "invalid value `{value}` for `{key}` (expected {expected})"
            ),
        }
    }
}

impl std::error::Error for ParamError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_comma_semicolon_and_newline_separated_pairs() {
        let params =
            Params::parse("horizontal=true, vertical=false\nradius=4;iterations=3").unwrap();

        assert_eq!(params.get("horizontal"), Some("true"));
        assert_eq!(params.get("vertical"), Some("false"));
        assert_eq!(params.get("radius"), Some("4"));
        assert_eq!(params.get("iterations"), Some("3"));
    }

    #[test]
    fn empty_input_yields_defaults() {
        let params = Params::parse("").unwrap();

        assert!(params.get("horizontal").is_none());
        assert!(!params.get_bool("horizontal", false).unwrap());
        assert!(params.get_bool("horizontal", true).unwrap());
        assert_eq!(params.get_u32("radius", 7).unwrap(), 7);
    }

    #[test]
    fn unknown_keys_are_ignored_by_getters() {
        let params = Params::parse("unknown=whatever,horizontal=true").unwrap();

        assert_eq!(params.get("horizontal"), Some("true"));
        assert!(params.get_bool("horizontal", false).unwrap());
        assert!(params.get("missing").is_none());
    }

    #[test]
    fn accepts_comments_and_blank_entries() {
        let params =
            Params::parse("# leading comment\nhorizontal=true,,\nradius=2 # inline").unwrap();

        assert_eq!(params.get("horizontal"), Some("true"));
        assert_eq!(params.get("radius"), Some("2"));
    }

    #[test]
    fn duplicate_keys_last_value_wins() {
        let params = Params::parse("radius=1,radius=9").unwrap();

        assert_eq!(params.get_u32("radius", 3).unwrap(), 9);
    }

    #[test]
    fn accepts_only_lowercase_true_and_false() {
        for (value, expected) in [("true", true), ("false", false)] {
            let parsed = Params::parse(&format!("flag={value}")).unwrap();

            assert_eq!(parsed.get_bool("flag", !expected).unwrap(), expected);
        }

        for unsupported in ["TRUE", "False", "yes", "no", "on", "off", "1", "0"] {
            let parsed = Params::parse(&format!("flag={unsupported}")).unwrap();

            assert!(
                parsed.get_bool("flag", false).is_err(),
                "`{unsupported}` should not be accepted as a boolean"
            );
        }
    }

    #[test]
    fn rejects_non_boolean_value() {
        let params = Params::parse("horizontal=perhaps").unwrap();
        let error = params.get_bool("horizontal", false).unwrap_err();

        assert_eq!(
            error,
            ParamError::InvalidValue {
                key: "horizontal".to_owned(),
                value: "perhaps".to_owned(),
                expected: "`true` or `false`",
            }
        );
    }

    #[test]
    fn rejects_non_numeric_value() {
        let params = Params::parse("radius=many").unwrap();
        let error = params.get_u32("radius", 1).unwrap_err();

        assert!(matches!(
            error,
            ParamError::InvalidValue { ref key, .. } if key == "radius"
        ));
    }

    #[test]
    fn rejects_empty_value_for_typed_getters() {
        let params = Params::parse("radius=").unwrap();

        assert!(params.get_u32("radius", 1).is_err());
    }

    #[test]
    fn rejects_malformed_entry() {
        let error = Params::parse("horizontal").unwrap_err();

        assert_eq!(
            error,
            ParamError::MalformedEntry {
                entry: "horizontal".to_owned(),
            }
        );
    }
}
