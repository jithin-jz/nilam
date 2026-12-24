//! Everything that calls Windows. Outside this module the app is safe code.

#[expect(
    clippy::inline_always,
    reason = "from the macro that declares one of the text engine's interfaces"
)]
pub mod access;
pub mod background;
pub mod canvas;
pub mod display;
#[expect(
    clippy::inline_always,
    clippy::too_many_arguments,
    reason = "from the macros that declare the text engine's interfaces"
)]
pub mod edit;
pub mod imaging;
pub mod machine;
pub mod media;
pub mod monitors;
pub mod network;
pub mod registry;
pub mod shadow;
pub mod shape;
pub mod shell;
pub mod signal;
pub mod start_menu;
pub mod taskbar;
pub mod tray;
pub mod window;
