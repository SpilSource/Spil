use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{EXTENSIONS, MAX_PATH_LEN, MAX_SEGMENT_LEN, PathError};

const PREFIX: &str = "assets/";

pub(super) const SCHEMA_PATTERN: &str = r"^assets/([A-Za-z0-9_-][A-Za-z0-9._-]*/)*[A-Za-z0-9_-][A-Za-z0-9._-]*\.(png|jpe?g|webp|gif|svg|wav|ogg|mp3|flac)$";

/// A repo-relative path under `assets/`.
///
/// The grammar is strict enough that a path can never escape `assets/` or name a hidden file,
/// regardless of the platform it is later resolved on.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(try_from = "String", into = "String")]
#[ts(type = "string")]
pub struct AssetPath(String);

impl AssetPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn is_reserved_windows_name(stem: &str) -> bool {
    let lower = stem.to_ascii_lowercase();
    if matches!(lower.as_str(), "con" | "prn" | "aux" | "nul") {
        return true;
    }
    ["com", "lpt"].iter().any(|device| {
        lower
            .strip_prefix(device)
            .is_some_and(|n| matches!(n.as_bytes(), [b'0'..=b'9']))
    })
}

fn check_segment(segment: &str) -> Result<(), PathError> {
    if segment.is_empty() {
        return Err(PathError::EmptySegment);
    }
    if segment == ".." {
        return Err(PathError::ParentDir);
    }
    if segment.starts_with('.') {
        return Err(PathError::HiddenSegment(segment.to_owned()));
    }
    if segment.len() > MAX_SEGMENT_LEN {
        return Err(PathError::SegmentTooLong);
    }
    if segment.contains('\\') {
        return Err(PathError::Backslash);
    }
    if segment.contains(':') {
        return Err(PathError::Colon);
    }
    if let Some(ch) = segment
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')))
    {
        return Err(PathError::InvalidChar {
            segment: segment.to_owned(),
            ch,
        });
    }
    let stem = segment.split('.').next().unwrap_or(segment);
    if is_reserved_windows_name(stem) {
        return Err(PathError::ReservedName(stem.to_owned()));
    }
    Ok(())
}

impl FromStr for AssetPath {
    type Err = PathError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let rest = s.strip_prefix(PREFIX).ok_or(PathError::MissingPrefix)?;
        if s.len() > MAX_PATH_LEN {
            return Err(PathError::TooLong);
        }
        rest.split('/').try_for_each(check_segment)?;
        let extension = s.rsplit_once('.').map(|(_, ext)| ext);
        if !extension.is_some_and(|ext| EXTENSIONS.contains(&ext)) {
            return Err(PathError::BadExtension);
        }
        Ok(Self(s.to_owned()))
    }
}

impl TryFrom<String> for AssetPath {
    type Error = PathError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<AssetPath> for String {
    fn from(value: AssetPath) -> Self {
        value.0
    }
}

impl fmt::Display for AssetPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl JsonSchema for AssetPath {
    fn schema_name() -> Cow<'static, str> {
        "AssetPath".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "pattern": SCHEMA_PATTERN,
            "maxLength": MAX_PATH_LEN,
            "description": "Repo-relative path under `assets/` with a lowercase media extension."
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reason(input: &str) -> String {
        input.parse::<AssetPath>().unwrap_err().to_string()
    }

    #[test]
    fn accepts_valid_paths() {
        for ok in [
            "assets/icons/mute.png",
            "assets/a.b.c/x_y-z.ogg",
            "assets/_x/0.wav",
            "assets/sounds/Airhorn2.mp3",
            "assets/i.svg",
            "assets/i.jpeg",
        ] {
            assert!(ok.parse::<AssetPath>().is_ok(), "rejected {ok:?}");
        }
    }

    #[test]
    fn requires_the_assets_prefix() {
        assert_eq!(reason("icons/mute.png"), "must start with `assets/`");
        assert_eq!(reason("/assets/mute.png"), "must start with `assets/`");
        assert_eq!(reason("Assets/mute.png"), "must start with `assets/`");
        assert_eq!(reason("assets"), "must start with `assets/`");
    }

    #[test]
    fn rejects_parent_and_hidden_segments() {
        assert_eq!(reason("assets/../etc/x.png"), "contains a `..` segment");
        assert_eq!(reason("assets/icons/../x.png"), "contains a `..` segment");
        assert_eq!(
            reason("assets/.hidden/x.png"),
            "segment `.hidden` starts with a dot"
        );
        assert_eq!(
            reason("assets/.store/sha256/x.png"),
            "segment `.store` starts with a dot"
        );
        assert_eq!(reason("assets/./x.png"), "segment `.` starts with a dot");
    }

    #[test]
    fn rejects_empty_segments() {
        assert_eq!(reason("assets//x.png"), "contains an empty segment");
        assert_eq!(reason("assets/x/"), "contains an empty segment");
        assert_eq!(reason("assets/"), "contains an empty segment");
    }

    #[test]
    fn rejects_backslash_colon_and_other_characters() {
        assert_eq!(reason("assets\\x.png"), "must start with `assets/`");
        assert_eq!(reason("assets/a\\b.png"), "contains a backslash");
        assert_eq!(reason("assets/a:b.png"), "contains a colon");
        assert_eq!(
            reason("assets/a b.png"),
            "segment `a b.png` contains invalid character ' '"
        );
        assert_eq!(
            reason("assets/é.png"),
            "segment `é.png` contains invalid character 'é'"
        );
        assert!(reason("assets/a\0.png").contains("invalid character"));
    }

    #[test]
    fn rejects_windows_reserved_names() {
        for bad in ["con", "CON", "nul", "prn", "aux", "com1", "lpt9", "Com0"] {
            let input = format!("assets/{bad}.png");
            assert_eq!(
                reason(&input),
                format!("`{bad}` is a reserved name on Windows"),
                "{input}"
            );
        }
        assert_eq!(
            reason("assets/con/x.png"),
            "`con` is a reserved name on Windows"
        );
        assert!("assets/console.png".parse::<AssetPath>().is_ok());
        assert!("assets/com10.png".parse::<AssetPath>().is_ok());
    }

    #[test]
    fn enforces_length_limits() {
        let segment = "a".repeat(255);
        assert!(
            format!("assets/{}.png", &segment[..251])
                .parse::<AssetPath>()
                .is_ok()
        );
        assert_eq!(
            reason(&format!("assets/{segment}.png")),
            "a segment is longer than 255 bytes"
        );
        let deep = format!("assets/{}x.png", "dir/".repeat(130));
        assert_eq!(reason(&deep), "longer than 512 bytes");
    }

    #[test]
    fn extension_must_be_lowercase_and_allowed() {
        assert_eq!(
            reason("assets/x.PNG"),
            "extension must be one of png, jpg, jpeg, webp, gif, svg, wav, ogg, mp3, flac"
        );
        assert!(reason("assets/x.exe").starts_with("extension must be one of"));
        assert!(reason("assets/noext").starts_with("extension must be one of"));
        assert!(reason("assets/dir.png/x").starts_with("extension must be one of"));
    }

    #[test]
    fn serde_uses_the_string_form() {
        let path: AssetPath = serde_json::from_value(json!("assets/a.png")).unwrap();
        assert_eq!(path.as_str(), "assets/a.png");
        assert_eq!(serde_json::to_value(&path).unwrap(), json!("assets/a.png"));
        assert!(serde_json::from_value::<AssetPath>(json!("../a.png")).is_err());
    }

    #[test]
    fn schema_has_the_documented_pattern() {
        let schema = serde_json::to_value(schemars::schema_for!(AssetPath)).unwrap();
        assert_eq!(schema["type"], "string");
        assert_eq!(schema["maxLength"], 512);
        let pattern = schema["pattern"].as_str().unwrap();
        assert!(pattern.starts_with("^assets/"));
        assert!(pattern.contains("png|jpe?g|webp|gif|svg|wav|ogg|mp3|flac"));
    }
}
