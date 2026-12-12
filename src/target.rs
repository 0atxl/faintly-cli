//! Parsing for three-word slugs and complete plaintext or encrypted URLs.

use std::fmt;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use url::Url;
use zeroize::Zeroizing;

use crate::api::DEFAULT_SERVER_URL;

const KEY_BYTES: usize = 32;

/// The Faintly server currently accepts lowercase alphabetic slugs.
pub fn is_slug(value: &str) -> bool {
    !value.is_empty() && value.len() <= 128 && value.bytes().all(|byte| byte.is_ascii_lowercase())
}

#[derive(PartialEq, Eq)]
pub struct Target {
    origin: Url,
    slug: String,
    fragment_key: Option<Zeroizing<String>>,
}

impl Target {
    pub fn parse(value: &str) -> Result<Self, TargetError> {
        if is_slug(value) {
            return Ok(Self {
                origin: Url::parse(DEFAULT_SERVER_URL)
                    .expect("DEFAULT_SERVER_URL must remain a valid URL"),
                slug: value.to_owned(),
                fragment_key: None,
            });
        }

        let mut url = Url::parse(value).map_err(|_| TargetError::InvalidTarget)?;
        if !matches!(url.scheme(), "http" | "https")
            || url.host().is_none()
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
        {
            return Err(TargetError::InvalidTarget);
        }

        let mut segments = url.path_segments().ok_or(TargetError::InvalidTarget)?;
        let slug = segments.next().ok_or(TargetError::InvalidTarget)?;
        if !is_slug(slug) || segments.next().is_some() {
            return Err(TargetError::InvalidTarget);
        }
        let slug = slug.to_owned();

        let fragment_key = url
            .fragment()
            .map(validate_fragment_key)
            .transpose()?
            .map(Zeroizing::new);

        url.set_path("/");
        url.set_fragment(None);

        Ok(Self {
            origin: url,
            slug,
            fragment_key,
        })
    }

    pub fn origin(&self) -> &Url {
        &self.origin
    }

    pub fn slug(&self) -> &str {
        &self.slug
    }

    pub fn fragment_key(&self) -> Option<&str> {
        self.fragment_key.as_ref().map(|key| key.as_str())
    }
}

fn validate_fragment_key(value: &str) -> Result<String, TargetError> {
    let decoded = URL_SAFE_NO_PAD
        .decode(value)
        .map_err(|_| TargetError::InvalidFragmentKey)?;
    if decoded.len() != KEY_BYTES || URL_SAFE_NO_PAD.encode(decoded) != value {
        return Err(TargetError::InvalidFragmentKey);
    }
    Ok(value.to_owned())
}

impl fmt::Debug for Target {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Target")
            .field("origin", &self.origin)
            .field("slug", &self.slug)
            .field("has_fragment_key", &self.fragment_key.is_some())
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum TargetError {
    #[error("invalid paste slug or sharing URL")]
    InvalidTarget,
    #[error("invalid encryption key in URL fragment")]
    InvalidFragmentKey,
}

#[cfg(test)]
mod tests {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
    use url::Url;

    use super::{Target, TargetError, is_slug};

    const SLUG: &str = "radiantcolorfulpomeranian";

    fn key() -> String {
        URL_SAFE_NO_PAD.encode([7_u8; 32])
    }

    #[test]
    fn validates_slug_grammar() {
        assert!(is_slug(SLUG));
        assert!(!is_slug(""));
        assert!(!is_slug("has-dashes"));
        assert!(!is_slug("UPPERCASE"));
        assert!(!is_slug("slug1"));
    }

    #[test]
    fn parses_bare_slug_against_default_origin() {
        let target = Target::parse(SLUG).unwrap();
        assert_eq!(target.origin(), &Url::parse("https://faintly.cv/").unwrap());
        assert_eq!(target.slug(), SLUG);
        assert_eq!(target.fragment_key(), None);
    }

    #[test]
    fn parses_plaintext_and_encrypted_sharing_urls() {
        let plaintext = Target::parse(&format!("https://faintly.cv/{SLUG}")).unwrap();
        assert_eq!(plaintext.slug(), SLUG);
        assert_eq!(plaintext.fragment_key(), None);

        let encoded_key = key();
        let encrypted =
            Target::parse(&format!("https://paste.example:8443/{SLUG}#{encoded_key}")).unwrap();
        assert_eq!(
            encrypted.origin(),
            &Url::parse("https://paste.example:8443/").unwrap()
        );
        assert_eq!(encrypted.slug(), SLUG);
        assert_eq!(encrypted.fragment_key(), Some(encoded_key.as_str()));
    }

    #[test]
    fn target_debug_output_redacts_fragment_key() {
        let encoded_key = key();
        let target = Target::parse(&format!("https://faintly.cv/{SLUG}#{encoded_key}")).unwrap();
        let debug = format!("{target:?}");
        assert!(!debug.contains(&encoded_key));
        assert!(debug.contains("has_fragment_key"));
    }

    #[test]
    fn rejects_unsafe_or_ambiguous_urls() {
        for input in [
            "ftp://faintly.cv/radiantcolorfulpomeranian",
            "https://user@faintly.cv/radiantcolorfulpomeranian",
            "https://faintly.cv/radiantcolorfulpomeranian?key=secret",
            "https://faintly.cv/extra/radiantcolorfulpomeranian",
            "https://faintly.cv/radiantcolorfulpomeranian/",
            "https://faintly.cv/UPPERCASE",
        ] {
            assert_eq!(Target::parse(input), Err(TargetError::InvalidTarget));
        }
    }

    #[test]
    fn rejects_malformed_fragment_keys_without_echoing_them() {
        for fragment in ["", "short", "not+base64", &format!("{}=", key())] {
            let input = format!("https://faintly.cv/{SLUG}#{fragment}");
            let error = Target::parse(&input).unwrap_err();
            assert_eq!(error, TargetError::InvalidFragmentKey);
            if !fragment.is_empty() {
                assert!(!error.to_string().contains(fragment));
                assert!(!format!("{error:?}").contains(fragment));
            }
        }
    }
}
