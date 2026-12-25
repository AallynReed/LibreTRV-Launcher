#![windows_subsystem = "windows"]

mod app;
mod files;
mod kept;
mod look;
mod play;
mod server;
mod settings;
mod view;

pub const VERSION: &str = "2026.12.02a";

fn main() -> iced::Result {
    app::run()
}
