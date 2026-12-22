//! Small downloads and their checksums, for the app and the `nilam` command.

mod http;
mod sha256;

pub use http::{Answer, Request};
pub use sha256::sha256;
