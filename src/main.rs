#![windows_subsystem = "windows"]

mod app;
mod files;
mod install;
mod kept;
mod look;
mod play;
mod server;
mod settings;
mod update;
mod view;

pub const VERSION: &str = "2026.12.03a";

fn main() -> iced::Result {
    if install::settle() {
        return Ok(());
    }
    app::run()
}
