//! What Nilam decides, kept apart from the windows that show it.
//!
//! Every function here has a C# original in `src/`, and the two are compared
//! call by call: see `rust/README.md`. Where the original leans on a .NET
//! routine with a behaviour of its own (its JSON reader, its rounding, its idea
//! of a letter), that behaviour is ported too, because files written by one
//! version have to mean the same to the other.

pub mod apps;
pub mod atomic_file;
pub mod banner_text;
pub mod brightness;
pub mod json;
pub mod layout;
pub mod nls;
pub mod palette;
pub mod playback;
pub mod search;
pub mod semver;
pub mod settings;
pub mod stats;
pub mod store;
pub mod taskbar;
pub mod text;
pub mod time_text;
pub mod weather;
