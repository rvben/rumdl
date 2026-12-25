use std::fmt;
use std::str::FromStr;

/// The style for emphasis (MD049)
#[derive(Debug, PartialEq, Eq, Clone, Copy, Default, Hash, schemars::JsonSchema)]
pub enum EmphasisStyle {
    /// Consistent with the most prevalent emphasis style found (or first found if tied)
    #[default]
    #[schemars(rename = "consistent")]
    Consistent,
    /// Asterisk style (*)
    #[schemars(rename = "asterisk")]
    Asterisk,
    /// Underscore style (_)
    #[schemars(rename = "underscore")]
    Underscore,
}

impl fmt::Display for EmphasisStyle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EmphasisStyle::Asterisk => write!(f, "asterisk"),
            EmphasisStyle::Underscore => write!(f, "underscore"),
            EmphasisStyle::Consistent => write!(f, "consistent"),
        }
    }
}

impl FromStr for EmphasisStyle {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "asterisk" => Ok(EmphasisStyle::Asterisk),
            "underscore" => Ok(EmphasisStyle::Underscore),
            "consistent" => Ok(EmphasisStyle::Consistent),
            _ => Err(format!(
                "Invalid emphasis style: {s}. Valid options: asterisk, underscore, consistent"
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_emphasis_style_from_str() {
        assert_eq!("asterisk".parse(), Ok(EmphasisStyle::Asterisk));
        assert_eq!(" Underscore ".parse(), Ok(EmphasisStyle::Underscore));
        assert_eq!("CONSISTENT".parse(), Ok(EmphasisStyle::Consistent));
        for unknown in ["", "unknown", "asterix"] {
            assert!(unknown.parse::<EmphasisStyle>().is_err(), "{unknown:?}");
        }
    }
}
