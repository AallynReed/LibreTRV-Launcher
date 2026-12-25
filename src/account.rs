//! The Account tab: what the server's account page does, for one of the launcher's accounts. The
//! server opens it for the password and the account's code, never for a kept sign-in alone, and
//! what it gives in return stays in memory until the page is left.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iced::Task;
use iced::widget::{image, operation};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use ureq::Agent;
use zeroize::{Zeroize, Zeroizing};

use crate::app::{self, work};
use crate::server::{self, ServerInfo};
use crate::{files, kept, keys};

const ANSWER_MAX: u64 = 1024 * 1024;
const DATA_MAX: u64 = 512 * 1024 * 1024;

/// The server ends a sign-in to the page that is not used for so long.
const IDLE: Duration = Duration::from_secs(30 * 60);

/// How long the typing of a name rests before the server is asked about it.
const REST: Duration = Duration::from_millis(500);

/// What can be typed on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Password,
    New,
    Again,
    Name,
    Email,
    /// The code of a new address.
    Proof,
    /// The code that proves a second step.
    SetUp,
    /// The code of the account's second step.
    Code,
    /// The name that confirms the deletion.
    Confirm,
}

impl Field {
    const ALL: [Self; 9] = [
        Self::Password,
        Self::New,
        Self::Again,
        Self::Name,
        Self::Email,
        Self::Proof,
        Self::SetUp,
        Self::Code,
        Self::Confirm,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Password => "account-password",
            Self::New => "account-new",
            Self::Again => "account-again",
            Self::Name => "account-name",
            Self::Email => "account-email",
            Self::Proof => "account-proof",
            Self::SetUp => "account-set-up",
            Self::Code => "account-code",
            Self::Confirm => "account-confirm",
        }
    }

    pub fn is_password(self) -> bool {
        matches!(self, Self::Password | Self::New | Self::Again)
    }
}

/// What the page asks the server to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Act {
    Open,
    Show,
    Name,
    Password,
    Everywhere,
    Email,
    Prove,
    SetUp,
    TurnOn,
    Recovery,
    TurnOff,
    /// Shows the profile to anyone or to nobody.
    Profile(bool),
    /// Leaves the account off the public leaderboards, or not.
    OffBoards(bool),
    /// Takes back what the app of this number may see.
    Withdraw(i64),
    /// Signs out [`Page::ending`].
    End,
    Data,
    Delete,
    DeleteCode,
    Keep,
}

impl Act {
    fn path(self) -> &'static str {
        match self {
            Self::Open => "/open",
            Self::Show => "",
            Self::Name => "/name",
            Self::Password => "/password",
            Self::Everywhere => "/signout-everywhere",
            Self::Email => "/email",
            Self::Prove => "/email/code",
            Self::SetUp => "/two-factor",
            Self::TurnOn => "/two-factor/code",
            Self::Recovery => "/two-factor/recovery",
            Self::TurnOff => "/two-factor/off",
            Self::Profile(_) | Self::OffBoards(_) => "/privacy",
            Self::Withdraw(_) => "/apps/withdraw",
            Self::End => "/devices/end",
            Self::Data => "/data",
            Self::Delete => "/delete",
            Self::DeleteCode => "/delete/code",
            Self::Keep => "/keep",
        }
    }

    /// The id of the button that unfolds it.
    pub fn id(self) -> String {
        format!("account {self:?}")
    }

    /// Whether it ends every sign-in of the account, this launcher's too.
    pub fn ends_sign_ins(self) -> bool {
        matches!(self, Self::Password | Self::Everywhere | Self::TurnOn)
    }

    /// The fields that have to be filled in.
    fn needs(self, page: &Page) -> &'static [Field] {
        match self {
            Self::Open if page.asks_code.is_some() => &[Field::Password, Field::Code],
            Self::Open | Self::SetUp | Self::Recovery | Self::TurnOff => &[Field::Password],
            Self::Name => &[Field::Name],
            Self::Password => &[Field::Password, Field::New, Field::Again],
            Self::Email => &[Field::Email, Field::Password],
            Self::Prove => &[Field::Proof],
            Self::TurnOn => &[Field::SetUp],
            Self::Delete if page.deletes_with().is_some() => {
                &[Field::Password, Field::Code, Field::Confirm]
            }
            Self::Delete => &[Field::Password, Field::Confirm],
            Self::Show
            | Self::Everywhere
            | Self::Profile(_)
            | Self::OffBoards(_)
            | Self::Withdraw(_)
            | Self::End
            | Self::Data
            | Self::DeleteCode
            | Self::Keep => &[],
        }
    }

    /// The field that the server calls `name` in what it refused.
    fn field(self, name: &str) -> Option<Field> {
        Some(match (name, self) {
            ("password", _) => Field::Password,
            ("new_password", _) => Field::New,
            ("new_password2", _) => Field::Again,
            ("name", Self::Delete) => Field::Confirm,
            ("name", _) => Field::Name,
            ("email", _) => Field::Email,
            ("code", Self::Prove) => Field::Proof,
            ("code", Self::TurnOn) => Field::SetUp,
            ("code", _) => Field::Code,
            _ => return None,
        })
    }
}

/// What the server tells of an account. Times are Unix seconds.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct About {
    pub number: i64,
    pub name: Option<String>,
    /// The name that confirms the deletion.
    pub called: String,
    pub next_rename: Option<i64>,
    pub approved: bool,
    pub restrictions: Vec<Restriction>,
    pub deleted_at: Option<i64>,
    pub member_since: i64,
    pub last_login: Option<i64>,
    pub playing: Option<Playing>,
    pub mastery: i64,
    pub credits: i64,
    pub cubits: i64,
    pub clubs: Vec<Club>,
    pub logins: Vec<GameLogin>,
    /// Whether the server can mail a code.
    pub mails: bool,
    pub email: Option<String>,
    /// The new address whose code is to be typed.
    pub proving: Option<String>,
    /// Whether the server lets accounts have 2FA.
    pub two_factor_on: bool,
    pub two_factor: Option<TwoFactor>,
    /// Whether anyone may see the profile; an older server does not say.
    pub public_profile: Option<bool>,
    pub off_boards: bool,
    pub apps: Vec<Grant>,
    pub pages: Vec<SitePage>,
    /// What is signed in, the game's logins among them; an older server does not say.
    pub devices: Option<Vec<Device>>,
    /// The newest first; an older server does not say.
    pub history: Option<Vec<Happening>>,
    /// What the server has switched on; an older server does not say.
    pub features: Option<Vec<String>>,
}

impl About {
    /// Whether the server has `feature` on.
    pub fn has(&self, feature: &str) -> bool {
        self.features.as_ref().is_none_or(|on| on.iter().any(|name| name == feature))
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Device {
    /// What the server ends it by.
    #[serde(rename = "device")]
    pub id: String,
    /// `browser`, `launcher` or `game`.
    pub kind: String,
    pub name: String,
    pub address: Option<String>,
    pub signed_in: i64,
    /// Of a game's login, when it was first used.
    pub last_used: Option<i64>,
    pub ends: Option<i64>,
    /// It is this page.
    pub here: bool,
}

/// What the server calls a kept sign-in in the list of devices.
const KEPT: &str = "kept-";

impl Device {
    /// Whether it is a sign-in that a launcher keeps.
    pub fn is_kept(&self) -> bool {
        self.id.starts_with(KEPT)
    }
}

/// What the server calls the kept sign-in of `token` in the list of devices.
pub fn kept_id(token: &str) -> String {
    let digest = files::hex(&Sha256::digest(token.as_bytes()));
    format!("{KEPT}{}", &digest[..8])
}

/// A line of the security history.
#[derive(Debug, Clone, Deserialize)]
pub struct Happening {
    pub at: i64,
    pub says: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Restriction {
    pub what: String,
    pub ends: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Playing {
    pub since: i64,
    pub place: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Club {
    pub name: String,
    pub rank: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GameLogin {
    pub made: i64,
    pub address: Option<String>,
    pub first_used: Option<i64>,
    pub ends: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct TwoFactor {
    /// `app` or `email`.
    pub from: String,
    /// The recovery codes left.
    pub recovery: u32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Grant {
    pub app: i64,
    pub name: String,
    pub sees: Vec<String>,
    pub allowed: i64,
    pub last_used: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SitePage {
    pub title: String,
    pub path: String,
}

/// A second step that waits for the code that proves it.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
struct Begun {
    from: String,
    key: Option<Zeroizing<String>>,
    address: Option<Zeroizing<String>>,
    to: Option<String>,
}

/// What the server answers. Never logged.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Answer {
    outcome: String,
    said: String,
    why: Option<String>,
    field: Option<String>,
    from: Option<String>,
    session: Option<Zeroizing<String>>,
    /// The kept sign-in in place of the one that ended.
    pub token: Option<Zeroizing<String>>,
    pub account: Option<Box<About>>,
    codes: Vec<String>,
    setting_up: Option<Begun>,
    free: bool,
    others: Vec<String>,
}

impl Answer {
    pub fn is_done(&self) -> bool {
        self.outcome == "done"
    }

    /// What it was, for the log.
    pub fn outcome(&self) -> &str {
        &self.outcome
    }
}

/// Whom a request was for, so that a late answer reaches nobody else.
#[derive(Clone, PartialEq, Eq)]
pub struct Whom {
    pub server: String,
    pub name: String,
    turn: u64,
}

#[derive(Clone)]
pub struct Reply {
    pub whom: Whom,
    pub act: Act,
    /// The launcher had a kept sign-in and showed it to the server.
    pub had_token: bool,
    /// What the server calls this launcher's kept sign-in, when it has one.
    pub kept: Option<String>,
    /// The device that was to be signed out.
    pub ended: Option<String>,
    pub answer: Result<Box<Answer>, String>,
}

#[derive(Clone)]
pub enum Message {
    Show,
    Of(String),
    Typed(Field, String),
    Unfold(Act),
    Fold,
    ByMail(bool),
    Do(Act),
    /// Signs out the device of this id.
    End(String),
    Again,
    /// The typing of the name rested since this many changes.
    Rested(u64),
    Free(u64, Result<Box<Answer>, String>),
    Take(String),
    CopyCodes,
    CodesKept,
    CopyKey,
    Leave,
    Replied(Reply),
    Saved(Whom, Result<Option<PathBuf>, Refusal>),
}

/// Why the data was not saved.
#[derive(Clone)]
pub enum Refusal {
    Answered(Box<Answer>),
    Failed(String),
}

/// Where the page shows what went wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Spot {
    At(Field),
    Under(Act),
}

/// The second step being set up.
pub struct SettingUp {
    pub key: Option<Zeroizing<String>>,
    /// The code to scan, and how many dots wide it is.
    pub picture: Option<(image::Handle, u32)>,
    pub to: Option<String>,
}

/// What the server said about the name typed.
pub enum Free {
    Asking,
    Yes,
    No { why: String, others: Vec<String> },
}

#[derive(Default)]
pub struct Page {
    pub open: bool,
    /// The login name of the account shown.
    pub of: Option<String>,
    session: Option<Zeroizing<String>>,
    used: Option<Instant>,
    pub about: Option<Box<About>>,
    /// The change that is unfolded.
    pub unfolded: Option<Act>,
    /// The second step is to come by mail.
    pub by_mail: bool,
    typed: [String; Field::ALL.len()],
    /// The second step that opening asks for: `app` or `email`.
    pub asks_code: Option<String>,
    pub code_ask: String,
    pub working: Option<Act>,
    /// The device that is signed out, or was last.
    pub ending: Option<String>,
    /// What the server calls this launcher's kept sign-in.
    pub kept: Option<String>,
    pub wrong: Option<(Spot, String)>,
    pub said: Option<String>,
    pub free: Option<Free>,
    typings: u64,
    pub setting_up: Option<SettingUp>,
    /// Recovery codes, until the player has kept them.
    pub codes: Vec<String>,
    pub copied: bool,
    /// The server has no such page after all.
    pub absent: bool,
    turn: u64,
}

fn send(message: Message) -> app::Message {
    app::Message::Account(message)
}

fn focus(field: Field) -> Task<app::Message> {
    operation::focus(field.id()).chain(keys::show())
}

/// The website, for what the launcher cannot do.
pub fn website(info: &ServerInfo) -> String {
    format!("{}/signin", info.login.trim_end_matches('/'))
}

fn ask(
    agent: &Agent,
    info: &ServerInfo,
    path: &str,
    form: &[(&str, &str)],
) -> Result<Box<Answer>, String> {
    let mut answer = post(agent, info, path, form)?;
    let status = answer.status().as_u16();
    let body = answer.body_mut().with_config().limit(ANSWER_MAX);
    let text = Zeroizing::new(body.read_to_string().unwrap_or_default());
    read_answer(status, &text)
}

fn post(
    agent: &Agent,
    info: &ServerInfo,
    path: &str,
    form: &[(&str, &str)],
) -> Result<ureq::http::Response<ureq::Body>, String> {
    let url = format!("{}/launcher/account{path}", info.login.trim_end_matches('/'));
    agent.post(url).send_form(form.iter().copied()).map_err(|error| server::unreachable(&error))
}

fn read_answer(status: u16, text: &str) -> Result<Box<Answer>, String> {
    match serde_json::from_str::<Answer>(text) {
        Ok(answer) if !answer.outcome.is_empty() => Ok(Box::new(answer)),
        _ if status == 404 => {
            Ok(Box::new(Answer { outcome: "absent".into(), ..Answer::default() }))
        }
        _ => Err(t!("account.the_servers_answer_cannot_be_used").into()),
    }
}

/// Fetches the player's data to `file`, which is written whole or not at all.
fn download(agent: &Agent, info: &ServerInfo, session: &str, file: &Path) -> Result<(), Refusal> {
    let mut answer =
        post(agent, info, Act::Data.path(), &[("session", session)]).map_err(Refusal::Failed)?;
    let status = answer.status().as_u16();
    let body = answer.body_mut().with_config().limit(DATA_MAX);
    if status != 200 {
        let text = body.read_to_string().unwrap_or_default();
        return Err(match read_answer(status, &text) {
            Ok(answer) => Refusal::Answered(answer),
            Err(why) => Refusal::Failed(why),
        });
    }
    let data = body.read_to_vec().map_err(|error| Refusal::Failed(server::unreachable(&error)))?;
    save(file, &data)
        .map_err(|error| Refusal::Failed(t!("account.the_file_could_not_be_saved", error)))
}

fn save(file: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut part = file.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let saved = fs::write(&part, data).and_then(|()| fs::rename(&part, file));
    if saved.is_err() {
        let _ = fs::remove_file(&part);
    }
    saved
}

/// `address` as a QR code, dark on white whatever the theme.
fn picture(address: &str) -> Option<(image::Handle, u32)> {
    const BORDER: i32 = 4;
    if !address.starts_with("otpauth://") {
        return None;
    }
    let code = qrcodegen::QrCode::encode_text(address, qrcodegen::QrCodeEcc::Medium).ok()?;
    let dots = -BORDER..code.size() + BORDER;
    let mut pixels = Vec::new();
    for y in dots.clone() {
        for x in dots.clone() {
            let shade = if code.get_module(x, y) { 0 } else { 255 };
            pixels.extend([shade, shade, shade, 255]);
        }
    }
    let wide = u32::try_from(dots.len()).ok()?;
    Some((image::Handle::from_rgba(wide, wide, pixels), wide))
}

impl Page {
    pub fn text(&self, field: Field) -> &str {
        &self.typed[field as usize]
    }

    fn put(&mut self, field: Field, text: String) {
        self.typed[field as usize].zeroize();
        self.typed[field as usize] = text;
    }

    fn wipe(&mut self) {
        self.typed.iter_mut().for_each(Zeroize::zeroize);
        self.free = None;
    }

    pub fn is_signed_in(&self) -> bool {
        self.session.is_some()
    }

    /// Where the code comes from that deleting asks for, if it does.
    pub fn deletes_with(&self) -> Option<&str> {
        let about = self.about.as_ref().filter(|about| about.two_factor_on)?;
        about.two_factor.as_ref().map(|set| set.from.as_str())
    }

    /// Whether everything that `act` needs is there.
    pub fn may(&self, act: Act) -> bool {
        let filled = |field: &Field| !self.text(*field).trim().is_empty();
        self.working.is_none() && act.needs(self).iter().all(filled)
    }

    /// Whether what runs brings something that nobody but this page can show or keep.
    fn is_bound(&self) -> bool {
        self.is_ending() || self.working == Some(Act::Recovery)
    }

    /// Whether `field` is on the page for `act`.
    fn shows(&self, act: Act, field: Field) -> bool {
        let open = matches!(act, Act::Open | Act::Prove | Act::TurnOn);
        (open || self.unfolded == Some(act)) && act.needs(self).contains(&field)
    }

    /// Whether the account's sign-ins may be about to end, so that none is used meanwhile.
    pub fn is_ending(&self) -> bool {
        self.working.is_some_and(Act::ends_sign_ins)
    }

    /// Shows the page of `name`, or the one that was open.
    pub fn show(
        &mut self,
        name: Option<&str>,
        known: &[&str],
        agent: &Agent,
        info: &ServerInfo,
        server: &str,
    ) -> Task<app::Message> {
        self.open = true;
        if !self.codes.is_empty() {
            return Task::none();
        }
        let of = self.of.as_deref().filter(|of| self.session.is_some() || known.contains(of));
        let of = of.or(name).map(str::to_owned);
        if self.of != of {
            self.leave(agent, Some(info));
            self.of = of;
        }
        if self.used.is_some_and(|used| used.elapsed() > IDLE) {
            self.leave(agent, Some(info));
        }
        match self.session {
            Some(_) => self.start(Act::Show, agent, info, server),
            None => focus(Field::Password),
        }
    }

    /// Ends the sign-in to the page and forgets what it showed, but for recovery codes that the
    /// player has not kept yet.
    pub fn leave(&mut self, agent: &Agent, info: Option<&ServerInfo>) {
        if let (Some(session), Some(info)) = (self.session.take(), info.cloned()) {
            let agent = agent.clone();
            std::thread::spawn(move || post(&agent, &info, "/close", &[("session", &session)]));
        }
        self.wipe();
        let (open, of, turn) = (self.open, self.of.take(), self.turn + 1);
        let (codes, typings) = (std::mem::take(&mut self.codes), self.typings);
        *self = Self::default();
        (self.open, self.of, self.turn) = (open, of, turn);
        (self.codes, self.typings) = (codes, typings);
    }

    pub fn whom(&self, server: &str) -> Whom {
        let name = self.of.clone().unwrap_or_default();
        Whom { server: server.to_owned(), name, turn: self.turn }
    }

    /// Asks the server to do `act`, with what is typed for it.
    fn start(
        &mut self,
        act: Act,
        agent: &Agent,
        info: &ServerInfo,
        server: &str,
    ) -> Task<app::Message> {
        if !self.may(act) {
            return Task::none();
        }
        self.working = Some(act);
        self.wrong = None;
        if act != Act::Show {
            self.said = None;
        }
        let whom = self.whom(server);
        let session = self.session.clone().unwrap_or_default();
        let (agent, info) = (agent.clone(), info.clone());
        if act == Act::Data {
            let name = self.about.as_ref().and_then(|about| about.name.clone());
            return work(move || {
                let name = name.map_or_else(String::new, |name| format!("-{name}"));
                let picker = rfd::FileDialog::new()
                    .add_filter("JSON", &["json"])
                    .set_file_name(format!("libretrv{name}.json"));
                let saved = match picker.save_file() {
                    Some(file) => download(&agent, &info, &session, &file).map(|()| Some(file)),
                    None => Ok(None),
                };
                send(Message::Saved(whom, saved))
            });
        }
        let form = self.form(act);
        let ended = self.ending.clone().filter(|_| act == Act::End);
        work(move || {
            let kept = kept::load(&whom.server, &whom.name);
            let shown = kept.as_ref().filter(|_| act.ends_sign_ins());
            let token = shown.map(|token| ("token", token.as_str()));
            let mut fields: Vec<(&str, &str)> = vec![("session", session.as_str())];
            fields.extend(form.iter().map(|(name, value)| (*name, value.as_str())));
            fields.extend(token);
            let answer = ask(&agent, &info, act.path(), &fields);
            let (had_token, kept) = (token.is_some(), kept.as_ref().map(|token| kept_id(token)));
            send(Message::Replied(Reply { whom, act, had_token, kept, ended, answer }))
        })
    }

    fn form(&self, act: Act) -> Vec<(&'static str, Zeroizing<String>)> {
        let typed = |name, field: Field| {
            let text = self.text(field);
            let text = if field.is_password() { text } else { text.trim() };
            (name, Zeroizing::new(text.to_owned()))
        };
        let given = |name, text: String| (name, Zeroizing::new(text));
        let password = typed("password", Field::Password);
        match act {
            Act::Open => vec![
                given("username", self.of.clone().unwrap_or_default()),
                password,
                typed("code", Field::Code),
            ],
            Act::Name => vec![typed("name", Field::Name)],
            Act::Password => vec![
                password,
                typed("new_password", Field::New),
                typed("new_password2", Field::Again),
            ],
            Act::Email => vec![typed("email", Field::Email), password],
            Act::Prove => vec![typed("code", Field::Proof)],
            Act::SetUp => {
                let how = if self.by_mail { "email" } else { "app" };
                vec![given("how", how.to_owned()), password]
            }
            Act::TurnOn => vec![typed("code", Field::SetUp)],
            Act::Recovery | Act::TurnOff => vec![password],
            Act::Profile(_) | Act::OffBoards(_) => {
                let about = self.about.as_ref();
                let mut public = about.and_then(|about| about.public_profile).unwrap_or_default();
                let mut off = about.is_some_and(|about| about.off_boards);
                match act {
                    Act::Profile(on) => public = on,
                    Act::OffBoards(on) => off = on,
                    _ => {}
                }
                let on = [("public_profile", public), ("off_boards", off)];
                on.into_iter()
                    .filter(|(_, on)| *on)
                    .map(|(name, _)| given(name, "1".into()))
                    .collect()
            }
            Act::Withdraw(app) => vec![given("app", app.to_string())],
            Act::End => vec![given("device", self.ending.clone().unwrap_or_default())],
            Act::Delete => {
                vec![password, typed("name", Field::Confirm), typed("code", Field::Code)]
            }
            Act::Show | Act::Everywhere | Act::Data | Act::DeleteCode | Act::Keep => Vec::new(),
        }
    }

    pub fn update(
        &mut self,
        message: Message,
        agent: &Agent,
        info: &ServerInfo,
        server: &str,
    ) -> Task<app::Message> {
        match message {
            Message::Of(_) | Message::Leave if self.is_bound() => {}
            Message::Of(name) => {
                if self.of.as_deref() != Some(&name) && self.codes.is_empty() {
                    self.leave(agent, Some(info));
                    self.of = Some(name);
                    return focus(Field::Password);
                }
            }
            Message::Typed(field, typed) => {
                self.put(field, typed);
                if self.wrong.as_ref().is_some_and(|(spot, _)| *spot == Spot::At(field)) {
                    self.wrong = None;
                }
                if field == Field::Name {
                    return self.rest();
                }
            }
            Message::Unfold(act) => {
                self.fold();
                self.unfolded = Some(act);
                self.said = None;
                let first = act.needs(self).first().copied();
                return first.map_or_else(keys::show, focus);
            }
            Message::Fold if self.working.is_some() => {}
            Message::Fold => {
                let was = self.unfolded;
                self.fold();
                return was.map_or_else(Task::none, |act| operation::focus(act.id()));
            }
            Message::ByMail(by_mail) => self.by_mail = by_mail,
            Message::Do(act) => return self.start(act, agent, info, server),
            Message::End(device) => {
                if self.may(Act::End) {
                    self.ending = Some(device);
                    return self.start(Act::End, agent, info, server);
                }
            }
            Message::Again => {
                self.put(Field::Code, String::new());
                let asked = self.asks_code.take();
                let task = self.start(Act::Open, agent, info, server);
                self.asks_code = asked;
                return task;
            }
            Message::Rested(typings) if typings == self.typings => {
                let name = self.text(Field::Name).trim().to_owned();
                let Some(session) = self.session.clone().filter(|_| !name.is_empty()) else {
                    return Task::none();
                };
                let (agent, info) = (agent.clone(), info.clone());
                return work(move || {
                    let form = [("session", session.as_str()), ("name", name.as_str())];
                    send(Message::Free(typings, ask(&agent, &info, "/name/free", &form)))
                });
            }
            Message::Rested(_) => {}
            Message::Free(typings, answer) if typings == self.typings => {
                self.free = match answer {
                    Ok(answer) if answer.is_done() && answer.free => Some(Free::Yes),
                    Ok(answer) => {
                        let Answer { why, others, .. } = *answer;
                        why.map(|why| Free::No { why, others })
                    }
                    // The button asks again anyway.
                    Err(_) => None,
                };
            }
            Message::Free(..) => {}
            Message::Take(name) => {
                self.put(Field::Name, name);
                self.wrong = None;
                self.typings += 1;
                self.free = Some(Free::Yes);
                return focus(Field::Name);
            }
            Message::CopyCodes => {
                self.copied = true;
                return iced::clipboard::write(self.codes.join("\r\n"));
            }
            Message::CodesKept => {
                self.codes.iter_mut().for_each(Zeroize::zeroize);
                self.codes.clear();
                self.copied = false;
                if self.session.is_none() {
                    return focus(Field::Password);
                }
            }
            Message::CopyKey => {
                let key = self.setting_up.as_ref().and_then(|begun| begun.key.as_ref());
                if let Some(key) = key {
                    self.copied = true;
                    return iced::clipboard::write(key.replace(' ', ""));
                }
            }
            Message::Leave => {
                self.leave(agent, Some(info));
                return focus(Field::Password);
            }
            Message::Replied(reply) => {
                if reply.whom == self.whom(server) {
                    self.kept = reply.kept;
                    return self.replied(reply.act, reply.answer);
                }
                // An answer that came too late still opened a sign-in, which nobody uses.
                let opened = reply.answer.ok().and_then(|answer| answer.session);
                if let Some(session) = opened.filter(|_| reply.whom.server == server) {
                    let (agent, info) = (agent.clone(), info.clone());
                    std::thread::spawn(move || {
                        post(&agent, &info, "/close", &[("session", &session)])
                    });
                }
            }
            Message::Saved(whom, saved) if whom == self.whom(server) => {
                self.used = Some(Instant::now());
                let answer = match saved {
                    Ok(file) => {
                        self.working = None;
                        self.said = file.map(|file| t!("account.saved_as", file = file.display()));
                        return Task::none();
                    }
                    Err(Refusal::Answered(answer)) => Ok(answer),
                    Err(Refusal::Failed(why)) => Err(why),
                };
                return self.replied(Act::Data, answer);
            }
            Message::Saved(..) => {}
            Message::Show => return Task::none(),
        }
        Task::none()
    }

    /// Leaves the tab for another: the page stays open, and what was typed is forgotten.
    pub fn hide(&mut self) {
        if std::mem::take(&mut self.open) {
            self.fold();
            self.wipe_secrets();
            self.asks_code = None;
            if self.codes.is_empty() {
                self.said = None;
            }
        }
    }

    /// Folds the change that is unfolded, and forgets what was typed for it.
    pub fn fold(&mut self) {
        self.unfolded = None;
        self.wrong = None;
        for field in Field::ALL {
            // These two belong to what waits for a code, not to a change that unfolds.
            if !matches!(field, Field::Proof | Field::SetUp) && self.is_signed_in() {
                self.put(field, String::new());
            }
        }
        self.free = None;
    }

    fn rest(&mut self) -> Task<app::Message> {
        self.typings += 1;
        self.free = (!self.text(Field::Name).trim().is_empty()).then_some(Free::Asking);
        let typings = self.typings;
        work(move || {
            std::thread::sleep(REST);
            send(Message::Rested(typings))
        })
    }

    fn replied(&mut self, act: Act, answer: Result<Box<Answer>, String>) -> Task<app::Message> {
        self.working = None;
        self.used = Some(Instant::now());
        let answer = match answer {
            Ok(answer) => *answer,
            Err(why) => {
                self.wipe_secrets();
                let changes = !matches!(act, Act::Open | Act::Show | Act::Data);
                let unsure = t!("account.it_may_have_been_done_all");
                let why = if changes { format!("{why} {unsure}") } else { why };
                self.wrong = Some((Spot::Under(act), why));
                return Task::none();
            }
        };
        if !answer.is_done() {
            return self.refused(act, answer);
        }
        if act != Act::DeleteCode {
            self.wipe_secrets();
        }
        if answer.session.is_some() {
            self.session = answer.session;
        } else if act == Act::Password {
            self.session = None;
            self.about = None;
        }
        if answer.account.is_some() {
            self.about = answer.account;
        }
        if !answer.said.is_empty() {
            self.said = Some(answer.said);
        }
        match act {
            Act::Open => {
                self.asks_code = None;
                return keys::let_go();
            }
            // The page may be shown again while something is typed.
            Act::Show => return Task::none(),
            Act::DeleteCode => return focus(Field::Password),
            Act::Prove => self.put(Field::Proof, String::new()),
            Act::TurnOn => {
                self.put(Field::SetUp, String::new());
                self.setting_up = None;
            }
            _ => {}
        }
        self.fold();
        self.copied = false;
        self.codes = answer.codes;
        if let Some(begun) = answer.setting_up {
            let picture = begun.address.as_ref().and_then(|address| picture(address));
            let to = begun.to.filter(|_| begun.from == "email");
            self.setting_up = Some(SettingUp { key: begun.key, picture, to });
            self.put(Field::SetUp, String::new());
            return focus(Field::SetUp);
        }
        if act == Act::Email {
            self.put(Field::Proof, String::new());
            return focus(Field::Proof);
        }
        let act = match act {
            // Both are the one button of their section.
            Act::Keep => Act::Delete,
            // Its own button went with it.
            Act::End => Act::Everywhere,
            act => act,
        };
        operation::focus(act.id())
    }

    fn refused(&mut self, act: Act, answer: Answer) -> Task<app::Message> {
        let failed = t!("account.the_server_could_not_do_that");
        let why = answer.why.unwrap_or_else(|| failed.to_owned());
        match answer.outcome.as_str() {
            "absent" => {
                self.absent = act == Act::Open || self.session.is_none();
                self.wipe_secrets();
                if !self.absent {
                    self.wrong = Some((Spot::Under(act), failed.to_owned()));
                }
                return Task::none();
            }
            "signed_out" => {
                self.wipe();
                (self.session, self.about, self.setting_up) = (None, None, None);
                (self.asks_code, self.unfolded) = (None, None);
                self.wrong = Some((Spot::Under(Act::Open), why));
                return focus(Field::Password);
            }
            // The password is gone when the tab was left meanwhile.
            "code_needed" if act == Act::Open && self.text(Field::Password).is_empty() => {
                return focus(Field::Password);
            }
            "code_needed" if act == Act::Open => {
                self.asks_code = Some(answer.from.unwrap_or_default());
                self.code_ask = why;
                return focus(Field::Code);
            }
            _ => {}
        }
        let field = answer.field.and_then(|name| act.field(&name));
        let shown = field.filter(|field| self.shows(act, *field));
        if let Some(code @ (Field::Code | Field::Proof | Field::SetUp)) = field {
            self.put(code, String::new());
        }
        if act != Act::Open || field != Some(Field::Code) {
            self.wipe_secrets();
            if act == Act::Open {
                self.asks_code = None;
            }
        }
        // It is signed out already.
        if act == Act::End
            && answer.outcome == "unknown"
            && let Some(devices) = self.about.as_mut().and_then(|about| about.devices.as_mut())
        {
            devices.retain(|device| Some(&device.id) != self.ending.as_ref());
        }
        // Without a field at fault, what waited for its code has ended.
        let act = match act {
            Act::TurnOn if field.is_none() => {
                self.setting_up = None;
                Act::SetUp
            }
            Act::Prove if field.is_none() => {
                if let Some(about) = &mut self.about {
                    about.proving = None;
                }
                Act::Email
            }
            act => act,
        };
        self.wrong = Some((shown.map_or(Spot::Under(act), Spot::At), why));
        shown.map_or_else(Task::none, focus)
    }

    /// Passwords and the account's code are typed for one request.
    fn wipe_secrets(&mut self) {
        for field in [Field::Password, Field::New, Field::Again, Field::Code] {
            self.put(field, String::new());
        }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        self.typed.iter_mut().for_each(Zeroize::zeroize);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_is_saved_whole_or_not_at_all() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("data.json");
        fs::write(&file, "old").unwrap();
        save(&file, b"new").unwrap();
        assert_eq!(fs::read(&file).unwrap(), b"new");
        let blocked = folder.path().join("folder");
        fs::create_dir_all(blocked.join("inside")).unwrap();
        assert!(save(&blocked, b"new").is_err());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 2, "no part is left");
    }

    /// A server that answers one request with `answer`, and then tells what the request was.
    fn once(answer: String) -> (ServerInfo, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let login = format!("http://{}", listener.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut asked = Vec::new();
            while !String::from_utf8_lossy(&asked).contains("session=s1") {
                let mut some = [0; 4096];
                let read = stream.read(&mut some).unwrap();
                assert!(read > 0);
                asked.extend_from_slice(&some[..read]);
            }
            stream.write_all(answer.as_bytes()).unwrap();
            String::from_utf8(asked).unwrap()
        });
        let info =
            format!(r#"{{"name":"Example","login":"{login}","game":"example.org:1","build":"X"}}"#);
        (serde_json::from_str(&info).unwrap(), asked)
    }

    #[test]
    fn data_comes_whole_or_leaves_no_file() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("data.json");
        let agent = server::agent();
        let head = "Content-Type: application/json\r\nConnection: close\r\nContent-Length:";
        let (info, asked) = once(format!("HTTP/1.1 200 OK\r\n{head} 9\r\n\r\n{{\"a\":123}}"));
        assert!(download(&agent, &info, "s1", &file).is_ok());
        assert_eq!(fs::read(&file).unwrap(), br#"{"a":123}"#);
        let asked = asked.join().unwrap();
        assert!(asked.starts_with("POST /launcher/account/data HTTP/1.1"), "{asked}");
        fs::remove_file(&file).unwrap();
        // The connection ends before the file does.
        let (info, _) = once(format!("HTTP/1.1 200 OK\r\n{head} 90\r\n\r\n{{\"a\""));
        assert!(matches!(download(&agent, &info, "s1", &file), Err(Refusal::Failed(_))));
        let no = r#"{"outcome":"signed_out","why":"No."}"#;
        let (info, _) = once(format!("HTTP/1.1 401 No\r\n{head} {}\r\n\r\n{no}", no.len()));
        let refused = download(&agent, &info, "s1", &file);
        assert!(matches!(refused, Err(Refusal::Answered(no)) if no.outcome() == "signed_out"));
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn one_privacy_choice_keeps_the_other() {
        let about = |public, off| About {
            public_profile: Some(public),
            off_boards: off,
            ..About::default()
        };
        let sent = |about, act| {
            let mut page = Page::default();
            page.about = Some(Box::new(about));
            page.form(act).into_iter().map(|(name, _)| name).collect::<Vec<_>>()
        };
        assert_eq!(sent(about(false, true), Act::Profile(true)), ["public_profile", "off_boards"]);
        assert_eq!(sent(about(true, true), Act::Profile(false)), ["off_boards"]);
        assert_eq!(sent(about(true, true), Act::OffBoards(false)), ["public_profile"]);
        assert!(sent(about(true, false), Act::Profile(false)).is_empty());
    }

    #[test]
    fn a_kept_sign_in_is_known_by_its_digest() {
        assert_eq!(kept_id("hello"), "kept-2cf24dba");
    }

    #[test]
    fn only_a_real_answer_counts() {
        let wrong = r#"{"outcome":"wrong_password","field":"password","why":"No."}"#;
        assert_eq!(read_answer(401, wrong).unwrap().outcome(), "wrong_password");
        assert_eq!(read_answer(404, "Not found").unwrap().outcome(), "absent");
        assert!(read_answer(502, "<html>").is_err() && read_answer(200, "{}").is_err());
    }

    #[test]
    fn only_a_setup_address_becomes_a_picture() {
        assert!(picture("https://example.org").is_none());
        let (_, wide) = picture("otpauth://totp/a?secret=JBSWY3DP").unwrap();
        assert!(wide > 21 + 8 - 1);
    }
}
