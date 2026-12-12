//! Wire models shared by the HTTP and cryptography layers.

use std::{fmt, str::FromStr};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Deserialize, Serialize};

pub const PLAINTEXT_VERSION: u8 = 1;
pub const CRYPTO_VERSION: u8 = 1;
pub const MAX_CONTENT_BYTES: usize = 1 << 20;
pub const MAX_TITLE_BYTES: usize = 200;
pub const MAX_LANGUAGE_BYTES: usize = 64;
pub const MAX_ENCRYPTED_PAYLOAD_BYTES: usize = MAX_CONTENT_BYTES + (4 << 10);
const AES_GCM_IV_BYTES: usize = 12;
const AES_GCM_TAG_BYTES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaintextPayload {
    pub version: u8,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub language: String,
    pub content: String,
}

impl PlaintextPayload {
    pub fn new(
        title: impl Into<String>,
        language: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            version: PLAINTEXT_VERSION,
            title: title.into(),
            language: language.into(),
            content: content.into(),
        }
    }

    pub fn validate(&self) -> Result<(), ValidationError> {
        if self.version != PLAINTEXT_VERSION {
            return Err(ValidationError::UnsupportedPlaintextVersion(self.version));
        }
        if self.content.is_empty() {
            return Err(ValidationError::ContentRequired);
        }
        validate_size(self.content.len(), MAX_CONTENT_BYTES, |actual, maximum| {
            ValidationError::ContentTooLarge { actual, maximum }
        })?;
        validate_size(self.title.len(), MAX_TITLE_BYTES, |actual, maximum| {
            ValidationError::TitleTooLarge { actual, maximum }
        })?;
        validate_size(
            self.language.len(),
            MAX_LANGUAGE_BYTES,
            |actual, maximum| ValidationError::LanguageTooLarge { actual, maximum },
        )
    }
}

fn validate_size(
    actual: usize,
    maximum: usize,
    error: fn(usize, usize) -> ValidationError,
) -> Result<(), ValidationError> {
    if actual > maximum {
        return Err(error(actual, maximum));
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Expiry {
    #[serde(rename = "1h")]
    OneHour,
    #[serde(rename = "24h")]
    OneDay,
    #[serde(rename = "72h")]
    ThreeDays,
}

impl fmt::Display for Expiry {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::OneHour => "1h",
            Self::OneDay => "24h",
            Self::ThreeDays => "72h",
        })
    }
}

impl FromStr for Expiry {
    type Err = ValidationError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "1h" => Ok(Self::OneHour),
            "24h" => Ok(Self::OneDay),
            "72h" => Ok(Self::ThreeDays),
            _ => Err(ValidationError::InvalidExpiry),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Algorithm {
    #[serde(rename = "A256GCM")]
    A256Gcm,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CiphertextEnvelope {
    pub version: u8,
    pub algorithm: Algorithm,
    pub iv: String,
    pub ciphertext: String,
}

impl CiphertextEnvelope {
    pub fn validate(&self) -> Result<(), ValidationError> {
        if self.version != CRYPTO_VERSION {
            return Err(ValidationError::UnsupportedCryptoVersion(self.version));
        }

        let iv = decode_base64url(&self.iv).ok_or(ValidationError::InvalidEnvelope)?;
        let ciphertext =
            decode_base64url(&self.ciphertext).ok_or(ValidationError::InvalidEnvelope)?;
        if iv.len() != AES_GCM_IV_BYTES || ciphertext.len() < AES_GCM_TAG_BYTES {
            return Err(ValidationError::InvalidEnvelope);
        }
        if ciphertext.len() > MAX_ENCRYPTED_PAYLOAD_BYTES {
            return Err(ValidationError::EncryptedPayloadTooLarge {
                actual: ciphertext.len(),
                maximum: MAX_ENCRYPTED_PAYLOAD_BYTES,
            });
        }
        Ok(())
    }
}

fn decode_base64url(value: &str) -> Option<Vec<u8>> {
    if value.is_empty() {
        return None;
    }
    let decoded = URL_SAFE_NO_PAD.decode(value).ok()?;
    (URL_SAFE_NO_PAD.encode(&decoded) == value).then_some(decoded)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "payload", rename_all = "lowercase")]
pub enum CreatePastePayload {
    Plaintext(PlaintextPayload),
    Encrypted(CiphertextEnvelope),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatePasteRequest {
    #[serde(flatten)]
    pub payload: CreatePastePayload,
    pub expiry: Expiry,
    pub burn_after_read: bool,
}

impl CreatePasteRequest {
    pub fn plaintext(payload: PlaintextPayload, expiry: Expiry, burn_after_read: bool) -> Self {
        Self {
            payload: CreatePastePayload::Plaintext(payload),
            expiry,
            burn_after_read,
        }
    }

    pub fn encrypted(envelope: CiphertextEnvelope, expiry: Expiry, burn_after_read: bool) -> Self {
        Self {
            payload: CreatePastePayload::Encrypted(envelope),
            expiry,
            burn_after_read,
        }
    }

    pub fn validate(&self) -> Result<(), ValidationError> {
        match &self.payload {
            CreatePastePayload::Plaintext(payload) => payload.validate(),
            CreatePastePayload::Encrypted(envelope) => envelope.validate(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatePasteResponse {
    pub slug: String,
    pub url: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PasteResponse {
    pub slug: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub payload: Option<PlaintextPayload>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub envelope: Option<CiphertextEnvelope>,
    pub is_encrypted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crypto_version: Option<u8>,
    pub burn_after_read: bool,
    pub expires_at: String,
    pub created_at: String,
}

impl PasteResponse {
    pub fn validate(&self) -> Result<(), ValidationError> {
        match (
            self.is_encrypted,
            &self.payload,
            &self.envelope,
            self.crypto_version,
        ) {
            (false, Some(payload), None, None) => payload.validate(),
            (true, None, Some(envelope), Some(CRYPTO_VERSION)) => envelope.validate(),
            _ => Err(ValidationError::InconsistentPasteResponse),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BurnConfirmation {
    pub burn_after_read: bool,
    pub is_encrypted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GetPasteResponse {
    Burn(BurnConfirmation),
    Paste(Box<PasteResponse>),
}

impl GetPasteResponse {
    pub fn validate(&self) -> Result<(), ValidationError> {
        match self {
            Self::Burn(confirmation) if confirmation.burn_after_read => Ok(()),
            Self::Burn(_) => Err(ValidationError::InconsistentPasteResponse),
            Self::Paste(paste) => paste.validate(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApiErrorBody {
    pub error: ApiError,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApiError {
    pub code: String,
    pub message: String,
    pub request_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValidationError {
    #[error("paste content is required")]
    ContentRequired,
    #[error("paste content is {actual} bytes; maximum is {maximum}")]
    ContentTooLarge { actual: usize, maximum: usize },
    #[error("title is {actual} bytes; maximum is {maximum}")]
    TitleTooLarge { actual: usize, maximum: usize },
    #[error("language is {actual} bytes; maximum is {maximum}")]
    LanguageTooLarge { actual: usize, maximum: usize },
    #[error("unsupported plaintext payload version {0}")]
    UnsupportedPlaintextVersion(u8),
    #[error("unsupported encrypted payload version {0}")]
    UnsupportedCryptoVersion(u8),
    #[error("invalid expiry; expected 1h, 24h, or 72h")]
    InvalidExpiry,
    #[error("invalid encrypted envelope")]
    InvalidEnvelope,
    #[error("encrypted payload is {actual} bytes; maximum is {maximum}")]
    EncryptedPayloadTooLarge { actual: usize, maximum: usize },
    #[error("paste response fields are inconsistent")]
    InconsistentPasteResponse,
}

#[cfg(test)]
mod tests {
    use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};

    use super::{
        Algorithm, ApiError, ApiErrorBody, BurnConfirmation, CiphertextEnvelope,
        CreatePastePayload, CreatePasteRequest, CreatePasteResponse, Expiry, GetPasteResponse,
        MAX_CONTENT_BYTES, MAX_LANGUAGE_BYTES, MAX_TITLE_BYTES, PasteResponse, PlaintextPayload,
        ValidationError,
    };

    fn plaintext() -> PlaintextPayload {
        PlaintextPayload::new("Example", "rust", "fn main() {}")
    }

    fn envelope() -> CiphertextEnvelope {
        CiphertextEnvelope {
            version: 1,
            algorithm: Algorithm::A256Gcm,
            iv: URL_SAFE_NO_PAD.encode([1_u8; 12]),
            ciphertext: URL_SAFE_NO_PAD.encode([2_u8; 16]),
        }
    }

    #[test]
    fn validates_plaintext_with_utf8_byte_limits() {
        assert!(plaintext().validate().is_ok());

        let empty = PlaintextPayload::new("", "", "");
        assert_eq!(empty.validate(), Err(ValidationError::ContentRequired));

        let title = PlaintextPayload::new("é".repeat(MAX_TITLE_BYTES / 2 + 1), "", "content");
        assert_eq!(
            title.validate(),
            Err(ValidationError::TitleTooLarge {
                actual: MAX_TITLE_BYTES + 2,
                maximum: MAX_TITLE_BYTES,
            })
        );

        let language = PlaintextPayload::new("", "é".repeat(MAX_LANGUAGE_BYTES / 2 + 1), "content");
        assert!(matches!(
            language.validate(),
            Err(ValidationError::LanguageTooLarge { .. })
        ));

        let content = PlaintextPayload::new("", "", "é".repeat(MAX_CONTENT_BYTES / 2 + 1));
        assert!(matches!(
            content.validate(),
            Err(ValidationError::ContentTooLarge { .. })
        ));
    }

    #[test]
    fn rejects_unsupported_plaintext_version() {
        let mut payload = plaintext();
        payload.version = 2;
        assert_eq!(
            payload.validate(),
            Err(ValidationError::UnsupportedPlaintextVersion(2))
        );
    }

    #[test]
    fn expiry_is_a_closed_wire_enum() {
        assert_eq!(serde_json::to_string(&Expiry::OneHour).unwrap(), "\"1h\"");
        assert_eq!(
            serde_json::from_str::<Expiry>("\"24h\"").unwrap(),
            Expiry::OneDay
        );
        assert!(serde_json::from_str::<Expiry>("\"7d\"").is_err());
    }

    #[test]
    fn create_request_cannot_mix_modes_and_payloads() {
        let plaintext_request = CreatePasteRequest::plaintext(plaintext(), Expiry::OneDay, false);
        let plaintext_value = serde_json::to_value(&plaintext_request).unwrap();
        assert_eq!(
            plaintext_value,
            serde_json::json!({
                "mode": "plaintext",
                "payload": {
                    "version": 1,
                    "title": "Example",
                    "language": "rust",
                    "content": "fn main() {}"
                },
                "expiry": "24h",
                "burn_after_read": false
            })
        );
        assert_eq!(
            serde_json::from_value::<CreatePasteRequest>(plaintext_value).unwrap(),
            plaintext_request
        );

        let encrypted = CreatePasteRequest::encrypted(envelope(), Expiry::ThreeDays, true);
        let value = serde_json::to_value(encrypted).unwrap();
        assert_eq!(value["mode"], "encrypted");
        assert_eq!(value["payload"]["algorithm"], "A256GCM");
        assert_eq!(value["expiry"], "72h");
        assert_eq!(value["burn_after_read"], true);
        assert!(matches!(
            CreatePasteRequest::plaintext(plaintext(), Expiry::OneHour, false).payload,
            CreatePastePayload::Plaintext(_)
        ));
    }

    #[test]
    fn validates_ciphertext_envelope_structure() {
        assert!(envelope().validate().is_ok());

        let mut invalid_iv = envelope();
        invalid_iv.iv = URL_SAFE_NO_PAD.encode([0_u8; 11]);
        assert_eq!(invalid_iv.validate(), Err(ValidationError::InvalidEnvelope));

        let mut padded = envelope();
        padded.iv.push('=');
        assert_eq!(padded.validate(), Err(ValidationError::InvalidEnvelope));

        let mut short_ciphertext = envelope();
        short_ciphertext.ciphertext = URL_SAFE_NO_PAD.encode([0_u8; 15]);
        assert_eq!(
            short_ciphertext.validate(),
            Err(ValidationError::InvalidEnvelope)
        );
    }

    #[test]
    fn decodes_current_response_shapes() {
        let created: CreatePasteResponse = serde_json::from_value(serde_json::json!({
            "slug": "radiantcolorfulpomeranian",
            "url": "https://faintly.cv/radiantcolorfulpomeranian",
            "expires_at": "2026-07-29T12:00:00Z"
        }))
        .unwrap();
        assert_eq!(created.slug, "radiantcolorfulpomeranian");

        let burn: GetPasteResponse = serde_json::from_value(serde_json::json!({
            "burn_after_read": true,
            "is_encrypted": false
        }))
        .unwrap();
        assert_eq!(
            burn,
            GetPasteResponse::Burn(BurnConfirmation {
                burn_after_read: true,
                is_encrypted: false,
            })
        );

        let paste: GetPasteResponse = serde_json::from_value(serde_json::json!({
            "slug": "radiantcolorfulpomeranian",
            "payload": {
                "version": 1,
                "title": "",
                "language": "text",
                "content": "hello"
            },
            "is_encrypted": false,
            "burn_after_read": false,
            "expires_at": "2026-07-29T12:00:00Z",
            "created_at": "2026-07-29T11:00:00Z"
        }))
        .unwrap();
        let GetPasteResponse::Paste(paste) = paste else {
            panic!("expected a full paste response");
        };
        assert!(paste.payload.is_some());
        assert!(paste.envelope.is_none());
        assert!(paste.validate().is_ok());
    }

    #[test]
    fn rejects_inconsistent_paste_response_fields() {
        let response = PasteResponse {
            slug: "radiantcolorfulpomeranian".into(),
            payload: Some(plaintext()),
            envelope: Some(envelope()),
            is_encrypted: false,
            crypto_version: None,
            burn_after_read: false,
            expires_at: "2026-07-29T12:00:00Z".into(),
            created_at: "2026-07-29T11:00:00Z".into(),
        };
        assert_eq!(
            response.validate(),
            Err(ValidationError::InconsistentPasteResponse)
        );
    }

    #[test]
    fn decodes_stable_error_envelope() {
        let response: ApiErrorBody = serde_json::from_value(serde_json::json!({
            "error": {
                "code": "not_found",
                "message": "Not found",
                "request_id": "request-1"
            }
        }))
        .unwrap();
        assert_eq!(
            response.error,
            ApiError {
                code: "not_found".into(),
                message: "Not found".into(),
                request_id: "request-1".into(),
            }
        );
    }

    #[test]
    fn rejects_unknown_model_fields() {
        let value = serde_json::json!({
            "version": 1,
            "title": "",
            "language": "",
            "content": "hello",
            "secret": "unexpected"
        });
        assert!(serde_json::from_value::<PlaintextPayload>(value).is_err());
    }
}
