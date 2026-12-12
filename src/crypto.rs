//! Local AES-256-GCM encryption and decryption.
//!
//! Fragment keys must never be sent to the Faintly backend or included in logs.

use std::fmt;

use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit, consts::U12},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use url::Url;
use zeroize::Zeroizing;

use crate::model::{Algorithm, CRYPTO_VERSION, CiphertextEnvelope, PlaintextPayload};

pub const KEY_BYTES: usize = 32;
pub const IV_BYTES: usize = 12;
pub const ALGORITHM: &str = "A256GCM";

pub struct EncryptedPayload {
    pub envelope: CiphertextEnvelope,
    key: Zeroizing<String>,
}

impl EncryptedPayload {
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl fmt::Debug for EncryptedPayload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EncryptedPayload")
            .field("envelope", &self.envelope)
            .field("has_key", &true)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Unable to decrypt this paste")]
pub struct DecryptionError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Unable to encrypt this paste")]
pub struct EncryptionError;

pub fn encrypt_payload(payload: &PlaintextPayload) -> Result<EncryptedPayload, EncryptionError> {
    payload.validate().map_err(|_| EncryptionError)?;
    let plaintext = Zeroizing::new(serde_json::to_vec(payload).map_err(|_| EncryptionError)?);
    let mut key = Zeroizing::new([0_u8; KEY_BYTES]);
    getrandom::fill(&mut key[..]).map_err(|_| EncryptionError)?;
    let mut iv = [0_u8; IV_BYTES];
    getrandom::fill(&mut iv).map_err(|_| EncryptionError)?;
    let nonce = Nonce::<U12>::from(iv);
    let cipher = Aes256Gcm::new_from_slice(&key[..]).map_err(|_| EncryptionError)?;
    let ciphertext = cipher
        .encrypt(&nonce, plaintext.as_ref())
        .map_err(|_| EncryptionError)?;

    Ok(EncryptedPayload {
        envelope: CiphertextEnvelope {
            version: CRYPTO_VERSION,
            algorithm: Algorithm::A256Gcm,
            iv: encode_base64url(&iv),
            ciphertext: encode_base64url(&ciphertext),
        },
        key: Zeroizing::new(encode_base64url(&key[..])),
    })
}

pub fn decrypt_payload(
    envelope: &CiphertextEnvelope,
    encoded_key: &str,
) -> Result<PlaintextPayload, DecryptionError> {
    let result = (|| {
        envelope.validate().map_err(|_| DecryptionError)?;
        let key = Zeroizing::new(decode_base64url(encoded_key).ok_or(DecryptionError)?);
        if key.len() != KEY_BYTES {
            return Err(DecryptionError);
        }
        let iv = decode_base64url(&envelope.iv).ok_or(DecryptionError)?;
        let ciphertext = decode_base64url(&envelope.ciphertext).ok_or(DecryptionError)?;
        let nonce = Nonce::<U12>::try_from(iv.as_slice()).map_err(|_| DecryptionError)?;
        let cipher = Aes256Gcm::new_from_slice(&key[..]).map_err(|_| DecryptionError)?;
        let plaintext = Zeroizing::new(
            cipher
                .decrypt(&nonce, ciphertext.as_ref())
                .map_err(|_| DecryptionError)?,
        );
        let payload: PlaintextPayload =
            serde_json::from_slice(&plaintext).map_err(|_| DecryptionError)?;
        payload.validate().map_err(|_| DecryptionError)?;
        Ok(payload)
    })();
    result.map_err(|_| DecryptionError)
}

pub fn with_key_fragment(url: &str, encoded_key: &str) -> Result<String, EncryptionError> {
    let key = decode_base64url(encoded_key).ok_or(EncryptionError)?;
    if key.len() != KEY_BYTES {
        return Err(EncryptionError);
    }
    let mut share_url = Url::parse(url).map_err(|_| EncryptionError)?;
    share_url.set_fragment(Some(encoded_key));
    Ok(share_url.into())
}

fn encode_base64url(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

fn decode_base64url(value: &str) -> Option<Vec<u8>> {
    if value.is_empty() {
        return None;
    }
    let decoded = URL_SAFE_NO_PAD.decode(value).ok()?;
    (URL_SAFE_NO_PAD.encode(&decoded) == value).then_some(decoded)
}

#[cfg(test)]
mod tests {
    use super::{
        ALGORITHM, DecryptionError, IV_BYTES, KEY_BYTES, decrypt_payload, encrypt_payload,
        with_key_fragment,
    };
    use crate::model::{Algorithm, CRYPTO_VERSION, CiphertextEnvelope, PlaintextPayload};

    const FIXED_KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8";

    fn fixed_empty_metadata_envelope() -> CiphertextEnvelope {
        CiphertextEnvelope {
            version: CRYPTO_VERSION,
            algorithm: Algorithm::A256Gcm,
            iv: "AAECAwQFBgcICQoL".into(),
            ciphertext: "PCCgfreWq3TjY626ncsMBPe64hbKWX1QGguE63ocYdVkMpTeje0w-xvKC4jm8woCzDEF4Ta5gafIR08a-7DGVjadfHEe_jr1".into(),
        }
    }
    fn fixed_envelope() -> CiphertextEnvelope {
        CiphertextEnvelope {
            version: CRYPTO_VERSION,
            algorithm: Algorithm::A256Gcm,
            iv: "AAECAwQFBgcICQoL".into(),
            ciphertext: "PCCgfreWq3TjY626ncsMBPe64hbKWbvEroBwCT9FIt5gfsmJzqZ3uk6GD4Hp7kZMiyEUr3b0wLVR4093bMHPzJhZqha881v2JMr0jgcULWciCYGVgohq".into(),
        }
    }

    fn unicode_payload() -> PlaintextPayload {
        PlaintextPayload::new("世界", "plaintext", "hello")
    }

    #[test]
    fn decrypts_the_browser_web_crypto_unicode_vector() {
        assert_eq!(ALGORITHM, "A256GCM");
        assert_eq!(
            decrypt_payload(&fixed_envelope(), FIXED_KEY),
            Ok(unicode_payload())
        );
    }

    #[test]
    fn encrypts_with_fresh_key_and_iv_and_round_trips() {
        let encrypted = encrypt_payload(&unicode_payload()).unwrap();
        let second = encrypt_payload(&unicode_payload()).unwrap();

        assert_eq!(encrypted.key().len(), 43);
        assert_eq!(encrypted.envelope.iv.len(), 16);
        assert_ne!(encrypted.key(), second.key());
        assert_ne!(encrypted.envelope.iv, second.envelope.iv);
        assert_eq!(KEY_BYTES, 32);
        assert_eq!(IV_BYTES, 12);
        assert_eq!(
            decrypt_payload(&encrypted.envelope, encrypted.key()),
            Ok(unicode_payload())
        );
    }

    #[test]
    fn round_trips_empty_optional_metadata() {
        let payload = PlaintextPayload::new("", "", "hello");
        let encrypted = encrypt_payload(&payload).unwrap();

        assert_eq!(
            decrypt_payload(&encrypted.envelope, encrypted.key()),
            Ok(payload.clone())
        );
        assert_eq!(
            decrypt_payload(&fixed_empty_metadata_envelope(), FIXED_KEY),
            Ok(payload)
        );
    }

    #[test]
    fn all_decryption_failures_are_generic() {
        let failures = [
            decrypt_payload(&fixed_envelope(), "bad"),
            decrypt_payload(
                &CiphertextEnvelope {
                    ciphertext: "not_base64".into(),
                    ..fixed_envelope()
                },
                FIXED_KEY,
            ),
            decrypt_payload(
                &CiphertextEnvelope {
                    version: 2,
                    ..fixed_envelope()
                },
                FIXED_KEY,
            ),
        ];
        assert!(
            failures
                .iter()
                .all(|result| *result == Err(DecryptionError))
        );
    }

    #[test]
    fn appends_only_a_valid_key_as_a_local_url_fragment() {
        let url = with_key_fragment("https://faintly.cv/quietbrightotter", FIXED_KEY).unwrap();
        assert_eq!(
            url,
            format!("https://faintly.cv/quietbrightotter#{FIXED_KEY}")
        );
        assert_eq!(
            with_key_fragment("https://faintly.cv/paste", "short"),
            Err(super::EncryptionError)
        );
    }
}
