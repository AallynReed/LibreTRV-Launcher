#![windows_subsystem = "windows"]

#[macro_use]
mod texts;

mod account;
mod account_view;
mod apart;
mod app;
mod assign;
mod discord;
mod files;
mod install;
mod kept;
mod keys;
mod log;
mod look;
mod mods;
mod mods_view;
mod moving;
mod one;
mod pc;
mod play;
mod profiles;
mod rules;
mod scene;
mod seasons;
mod server;
mod settings;
mod share;
mod shots;
mod uninstall;
mod update;
mod view;

pub const VERSION: &str = "2026.12.12a";

fn main() -> iced::Result {
    log_panics();
    texts::pick(settings::language(&settings::own_folder()));
    if uninstall::asked() {
        uninstall::run();
        return Ok(());
    }
    if install::settle() {
        return Ok(());
    }
    let wait = std::time::Duration::from_secs(if update::just_updated() { 15 } else { 0 });
    let _alone = match one::claim(&settings::own_folder(), wait) {
        Ok(Some(alone)) => alone,
        Ok(None) => return Ok(()),
        Err(why) => {
            log::Log::new(&settings::own_folder()).error(&why, &[]);
            let told =
                rfd::MessageDialog::new().set_title("LibreTRV Launcher").set_description(why);
            told.set_level(rfd::MessageLevel::Error).show();
            return Ok(());
        }
    };
    app::run()
}

fn log_panics() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        log::Log::new(&settings::own_folder()).error(&format!("The launcher broke: {panic}"), &[]);
        before(panic);
    }));
}
