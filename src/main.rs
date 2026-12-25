#![windows_subsystem = "windows"]

mod apart;
mod app;
mod assign;
mod files;
mod install;
mod kept;
mod look;
mod mods;
mod mods_view;
mod one;
mod play;
mod server;
mod settings;
mod update;
mod view;

pub const VERSION: &str = "2026.12.06a";

fn main() -> iced::Result {
    if install::settle() {
        return Ok(());
    }
    let wait = std::time::Duration::from_secs(if update::just_updated() { 15 } else { 0 });
    let Some(_alone) = one::claim(&settings::own_folder(), wait) else {
        return Ok(());
    };
    app::run()
}
