//! Reusable client primitives for the 0xbin CLI and future integrations.

pub mod api;
pub mod crypto;
pub mod error;
pub mod model;
pub mod target;

pub use error::{Error, Result};
