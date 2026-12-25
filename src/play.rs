//! Signing in and starting the game. The server's answer to a sign-in is a ticket; the game reads
//! it from the file that `[User] Ticket` names and skips its login window.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use serde::Deserialize;
use ureq::Agent;
use zeroize::Zeroizing;

use crate::server::{self, ServerInfo};

pub const EXE: &str = "Trove_x64.exe";
const CHANNEL: &str = "131";
const TICKET_MAX: u64 = 16 * 1024;
const TICKET_PREFIX: &str = "sign-in-";

/// How long the ticket's file stays for a game that is slow to start.
const TICKET_STAYS: Duration = Duration::from_secs(180);

/// A sign-in for the game, good for some hours. Never shown or logged.
#[derive(Clone)]
pub struct Ticket(Zeroizing<String>);

/// What the server answers to a sign-in.
#[derive(Clone)]
pub struct SignedIn {
    pub name: String,
    pub ticket: Ticket,
    /// What signs in next time in place of the password, when the player keeps the sign-in.
    pub token: Option<Zeroizing<String>>,
}

#[derive(Deserialize)]
struct Answer {
    name: String,
    ticket: Zeroizing<String>,
    #[serde(default)]
    token: Option<Zeroizing<String>>,
}

/// Why a sign-in failed.
#[derive(Clone)]
pub enum Refused {
    /// The server refused it.
    Told(String),
    /// The server did not answer as it should; the sign-in may still be good.
    Failed(String),
}

pub fn sign_in(
    agent: &Agent,
    info: &ServerInfo,
    name: &str,
    password: &str,
    keep: bool,
) -> Result<SignedIn, Refused> {
    let keep = if keep { "1" } else { "0" };
    let form = [("username", name), ("password", password), ("keep", keep)];
    ask(agent, info, "signin", &form)
}

/// Signs in with the token of a kept sign-in.
pub fn resume(agent: &Agent, info: &ServerInfo, token: &str) -> Result<SignedIn, Refused> {
    ask(agent, info, "resume", &[("token", token)])
}

/// Tells the server to forget a kept sign-in.
pub fn sign_out(agent: &Agent, info: &ServerInfo, token: &str) {
    let _ = agent.post(url(info, "signout")).send_form([("token", token)]);
}

fn url(info: &ServerInfo, what: &str) -> String {
    format!("{}/launcher/{what}", info.login.trim_end_matches('/'))
}

fn ask(
    agent: &Agent,
    info: &ServerInfo,
    what: &str,
    form: &[(&str, &str)],
) -> Result<SignedIn, Refused> {
    let sent = agent.post(url(info, what)).send_form(form.iter().copied());
    let mut answer = sent.map_err(|error| Refused::Failed(server::unreachable(&error)))?;
    let status = answer.status().as_u16();
    let body = answer.body_mut().with_config().limit(TICKET_MAX);
    let text = Zeroizing::new(body.read_to_string().unwrap_or_default());
    read_answer(status, &text)
}

fn read_answer(status: u16, text: &str) -> Result<SignedIn, Refused> {
    let whole = |ticket: &str| ticket.contains("Signature:") && ticket.contains("</authTicket>");
    let told = !text.trim().is_empty() && text.len() < 300 && !text.contains('<');
    match status {
        200 => match serde_json::from_str::<Answer>(text) {
            Ok(Answer { name, ticket, token }) if whole(&ticket) => {
                Ok(SignedIn { name, ticket: Ticket(ticket), token })
            }
            _ => Err(Refused::Failed("The server's answer cannot be used.".into())),
        },
        400 | 401 | 403 if told => Err(Refused::Told(text.trim().to_owned())),
        401 | 403 => Err(Refused::Told("The server refused the sign-in.".into())),
        429 if told => Err(Refused::Failed(text.trim().to_owned())),
        _ => Err(Refused::Failed("The server could not sign you in. Try again later.".into())),
    }
}

/// A game that this launcher started.
pub struct Game {
    child: Child,
    ticket: Option<PathBuf>,
    since: Instant,
}

impl Game {
    /// Whether the game still runs. The ticket's file goes once the game has had time to read it.
    pub fn runs(&mut self) -> bool {
        let runs = matches!(self.child.try_wait(), Ok(None));
        if !runs || self.since.elapsed() > TICKET_STAYS {
            self.forget();
        }
        runs
    }

    pub fn age(&self) -> Duration {
        self.since.elapsed()
    }

    fn forget(&mut self) {
        if let Some(path) = self.ticket.take()
            && fs::remove_file(&path).is_err()
            && path.exists()
        {
            self.ticket = Some(path);
        }
    }
}

impl Drop for Game {
    fn drop(&mut self) {
        self.forget();
    }
}

/// Starts the game in `folder` with `ticket`, its files in `own`, the launcher's data folder.
pub fn start(
    folder: &Path,
    own: &Path,
    info: &ServerInfo,
    ticket: &Ticket,
) -> Result<Game, String> {
    let exe = folder.join(EXE);
    if !exe.is_file() {
        return Err(format!("{EXE} is missing in {}.", folder.display()));
    }
    let failed = |error: std::io::Error| format!("The game could not be started: {error}.");
    fs::create_dir_all(own).map_err(failed)?;
    sweep(own);
    let key = match &info.public_key {
        Some(pem) => {
            let path = own.join("server.pem");
            fs::write(&path, pem).map_err(failed)?;
            Some(path)
        }
        None => None,
    };
    let file = write_ticket(own, ticket).map_err(failed)?;
    let child =
        Command::new(&exe).current_dir(folder).args(arguments(info, key.as_deref(), &file)).spawn();
    match child {
        Ok(child) => Ok(Game { child, ticket: Some(file), since: Instant::now() }),
        Err(error) => {
            let _ = fs::remove_file(&file);
            Err(failed(error))
        }
    }
}

fn arguments(info: &ServerInfo, key: Option<&Path>, ticket: &Path) -> Vec<String> {
    let mut settings = vec![
        format!("[Auth] ServerAddress = {}", info.login),
        format!("[Auth] ChannelId = {CHANNEL}"),
        format!("[AuthServer] Address = {}", info.game),
        format!("[User] Ticket = {}", ticket.display()),
    ];
    if let Some(key) = key {
        settings.push(format!("[KeyExchange] PublicKeyFile = {}", key.display()));
    }
    settings.into_iter().flat_map(|setting| ["-C".to_owned(), setting]).collect()
}

fn write_ticket(own: &Path, ticket: &Ticket) -> std::io::Result<PathBuf> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let unique = now.unwrap_or_default().as_nanos();
    let path = own.join(format!("{TICKET_PREFIX}{}-{unique}.txt", std::process::id()));
    let mut file = OpenOptions::new().write(true).create_new(true).open(&path)?;
    file.write_all(ticket.0.as_bytes())?;
    file.sync_data()?;
    Ok(path)
}

/// Removes the tickets that a launcher closed too early left behind.
pub fn sweep(own: &Path) {
    for entry in fs::read_dir(own).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let old = entry
            .metadata()
            .and_then(|about| about.modified())
            .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age > TICKET_STAYS));
        if old && name.to_string_lossy().starts_with(TICKET_PREFIX) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(public_key: Option<String>) -> ServerInfo {
        ServerInfo {
            name: "Example".into(),
            login: "https://login.example.org".into(),
            game: "play.example.org:37000".into(),
            public_key,
            files: None,
            build: "B".into(),
            notice: None,
            banner: None,
            banner_link: None,
            sign_up: None,
        }
    }

    #[test]
    fn the_game_gets_one_setting_per_argument() {
        let given =
            arguments(&info(None), Some(Path::new("C:/a b/server.pem")), Path::new("C:/a b/t.txt"));
        let want = [
            "-C",
            "[Auth] ServerAddress = https://login.example.org",
            "-C",
            "[Auth] ChannelId = 131",
            "-C",
            "[AuthServer] Address = play.example.org:37000",
            "-C",
            "[User] Ticket = C:/a b/t.txt",
            "-C",
            "[KeyExchange] PublicKeyFile = C:/a b/server.pem",
        ];
        assert_eq!(given, want);
    }

    #[test]
    fn a_ticket_is_written_whole_and_an_old_one_swept() {
        let dir = tempfile::tempdir().unwrap();
        let ticket = Ticket(Zeroizing::new("Signature: x\n<authTicket></authTicket>".into()));
        let path = write_ticket(dir.path(), &ticket).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), *ticket.0);
        sweep(dir.path());
        assert!(path.exists(), "a new one stays");
        let old = std::time::SystemTime::now() - TICKET_STAYS * 2;
        fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
        sweep(dir.path());
        assert!(!path.exists());
    }

    #[test]
    fn answers_are_read_and_refusals_told() {
        let ticket = "<authTicket>x</authTicket>\nSignature: y";
        let body = serde_json::json!({"name": "Someone", "ticket": ticket, "token": "t"});
        let read = read_answer(200, &body.to_string()).ok().unwrap();
        assert_eq!((read.name.as_str(), read.ticket.0.as_str()), ("Someone", ticket));
        assert_eq!(read.token.unwrap().as_str(), "t");
        let told = |status, text| match read_answer(status, text) {
            Err(Refused::Told(why)) => (true, why),
            Err(Refused::Failed(why)) => (false, why),
            Ok(_) => panic!("taken"),
        };
        assert_eq!(told(401, "Sign in again."), (true, "Sign in again.".into()));
        assert!(told(403, "").0 && !told(429, "Wait.").0 && !told(503, "down").0);
        assert!(!told(200, "<html>").0 && !told(502, "<html>").0);
        assert!(!told(200, r#"{"name": "x", "ticket": "none"}"#).0);
    }

    #[test]
    fn a_missing_game_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let ticket = Ticket(Zeroizing::new(String::new()));
        let told = start(dir.path(), dir.path(), &info(None), &ticket).err().unwrap();
        assert!(told.contains(EXE));
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
