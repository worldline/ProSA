//! Module for ProSA internal messaging object

pub mod simple_string_tvf;
pub mod traits;
pub mod tvf;

// re-export types used by TVF trait
pub use bytes;
pub use jiff;
#[cfg(feature = "msg-serde")]
pub use serde;
