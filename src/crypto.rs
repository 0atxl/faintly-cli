//! Local AES-256-GCM encryption and decryption.
//!
//! Fragment keys must never be sent to the 0xbin backend or included in logs.

pub const KEY_BYTES: usize = 32;
pub const IV_BYTES: usize = 12;
pub const CRYPTO_VERSION: u8 = 1;
pub const ALGORITHM: &str = "A256GCM";
