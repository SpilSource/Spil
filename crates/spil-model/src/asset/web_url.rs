use std::borrow::Cow;
use std::fmt;
use std::str::FromStr;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use url::Url;

use super::{MAX_URL_LEN, UrlError};

/// An absolute `https` or `http` URL in its normalized form.
///
/// The model only checks the grammar. Whether `http`, LAN hosts or IP literals may actually be
/// fetched is hub policy.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(try_from = "String", into = "String")]
#[ts(type = "string")]
pub struct AssetUrl(Url);

impl AssetUrl {
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn host(&self) -> &str {
        // Construction guarantees a host.
        self.0.host_str().unwrap_or_default()
    }
}

impl FromStr for AssetUrl {
    type Err = UrlError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.len() > MAX_URL_LEN {
            return Err(UrlError::TooLong);
        }
        let url = Url::parse(s).map_err(UrlError::Unparseable)?;
        if !matches!(url.scheme(), "https" | "http") {
            return Err(UrlError::UnsupportedScheme(url.scheme().to_owned()));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(UrlError::Userinfo);
        }
        if url.fragment().is_some() {
            return Err(UrlError::Fragment);
        }
        if url.host_str().is_none() {
            return Err(UrlError::Unparseable(url::ParseError::EmptyHost));
        }
        if url.as_str().len() > MAX_URL_LEN {
            return Err(UrlError::TooLong);
        }
        Ok(Self(url))
    }
}

impl TryFrom<String> for AssetUrl {
    type Error = UrlError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<AssetUrl> for String {
    fn from(value: AssetUrl) -> Self {
        value.0.into()
    }
}

impl fmt::Display for AssetUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.as_str())
    }
}

impl JsonSchema for AssetUrl {
    fn schema_name() -> Cow<'static, str> {
        "AssetUrl".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "string",
            "format": "uri",
            "pattern": "^https?://",
            "maxLength": MAX_URL_LEN,
            "description": "Absolute https or http URL without userinfo or fragment."
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reason(input: &str) -> String {
        input.parse::<AssetUrl>().unwrap_err().to_string()
    }

    #[test]
    fn accepts_https_and_http() {
        assert!("https://cdn.example.com/a.png".parse::<AssetUrl>().is_ok());
        assert!(
            "http://homeassistant.local:8123/x.wav"
                .parse::<AssetUrl>()
                .is_ok()
        );
        assert!("https://192.168.1.5/x.png".parse::<AssetUrl>().is_ok());
    }

    #[test]
    fn stores_the_normalized_form() {
        let url: AssetUrl = "HTTPS://CDN.Example.com:443/a/./b/../c.png?x=1"
            .parse()
            .unwrap();
        assert_eq!(url.as_str(), "https://cdn.example.com/a/c.png?x=1");
        assert_eq!(url.host(), "cdn.example.com");
    }

    #[test]
    fn rejects_other_schemes() {
        assert_eq!(
            reason("ftp://example.com/a.png"),
            "scheme `ftp` is not allowed (use https or http)"
        );
        assert!(reason("file:///etc/passwd").contains("scheme `file`"));
        assert!(reason("data:text/plain,hi").contains("scheme `data`"));
    }

    #[test]
    fn rejects_unparseable_and_hostless() {
        assert!(reason("not a url").starts_with("not a valid URL"));
        assert!(reason("https://").starts_with("not a valid URL"));
    }

    #[test]
    fn rejects_userinfo() {
        assert_eq!(
            reason("https://user@example.com/a.png"),
            "userinfo is not allowed"
        );
        assert_eq!(
            reason("https://user:pw@example.com/a.png"),
            "userinfo is not allowed"
        );
    }

    #[test]
    fn rejects_fragments() {
        assert_eq!(
            reason("https://example.com/a.png#x"),
            "fragment is not allowed"
        );
        assert_eq!(
            reason("https://example.com/a.png#"),
            "fragment is not allowed"
        );
    }

    #[test]
    fn rejects_overlong_urls() {
        let long = format!("https://example.com/{}", "a".repeat(2048));
        assert_eq!(reason(&long), "longer than 2048 bytes");
        let just_fits = format!(
            "https://example.com/{}",
            "a".repeat(2048 - "https://example.com/".len())
        );
        assert!(just_fits.parse::<AssetUrl>().is_ok());
    }

    #[test]
    fn serde_round_trips_normalized() {
        let url: AssetUrl = serde_json::from_value(json!("https://Example.com/a.png")).unwrap();
        assert_eq!(
            serde_json::to_value(&url).unwrap(),
            json!("https://example.com/a.png")
        );
    }

    #[test]
    fn schema_is_a_bounded_uri_string() {
        let schema = serde_json::to_value(schemars::schema_for!(AssetUrl)).unwrap();
        assert_eq!(schema["type"], "string");
        assert_eq!(schema["format"], "uri");
        assert_eq!(schema["maxLength"], 2048);
        assert_eq!(schema["pattern"], "^https?://");
    }
}
