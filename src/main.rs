#![windows_subsystem = "windows"]

#[macro_use]
mod texts;

mod account;
mod account_view;
mod ahead;
mod apart;
mod app;
mod assign;
mod bug;
mod discord;
mod files;
mod home;
mod install;
mod kept;
mod keys;
mod link;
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

pub const VERSION: &str = "2026.12.13a";

fn main() -> iced::Result {
    log_panics();
    let own = settings::own_folder();
    texts::pick(settings::language(&own));
    // First, so that nothing in a link counts as another argument.
    let link = link::asked(std::env::args_os().skip(1));
    if let Some(link) = &link {
        if let Err(error) = link::hand_over(&own, link) {
            log::Log::new(&own).error(&format!("The link was not handed over: {error}"), &[]);
        }
    } else if uninstall::asked() {
        uninstall::run();
        return Ok(());
    }
    if install::settle() {
        return Ok(());
    }
    let updated = link.is_none() && update::just_updated();
    let wait = std::time::Duration::from_secs(if updated { 15 } else { 0 });
    let _alone = match one::claim(&own, wait) {
        Ok(Some(alone)) => alone,
        Ok(None) => return Ok(()),
        Err(why) => {
            log::Log::new(&own).error(&why, &[]);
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
