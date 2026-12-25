//! What the launcher knows and does. Everything slow runs on a thread of its own and comes back
//! as a message; `view` draws the state.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use iced::futures::channel::{mpsc, oneshot};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::{image::Handle, operation};
use iced::{Size, Subscription, Task, Theme, window};
use ureq::Agent;
use zeroize::{Zeroize, Zeroizing};

use crate::files::{self, FileList, Progress};
use crate::play::{self, Game, Refused, SignedIn};
use crate::server::{self, ServerInfo};
use crate::settings::{self, Settings};
use crate::{kept, look, update, view};

/// A sign-in is good for 12 hours on the server; the launcher asks again a little before.
const SIGN_IN_LASTS: Duration = Duration::from_secs(11 * 3600);

/// A game that ends sooner than this did not start properly.
const TOO_SOON: Duration = Duration::from_secs(20);

pub fn run() -> iced::Result {
    let window = window::Settings {
        size: Size::new(1000.0, 640.0),
        min_size: Some(Size::new(820.0, 580.0)),
        icon: look::icon(),
        ..window::Settings::default()
    };
    iced::application(Launcher::boot, Launcher::update, view::view)
        .title(Launcher::title)
        .theme(|_: &Launcher| -> Theme { look::theme() })
        .subscription(Launcher::subscription)
        .default_font(look::FONT)
        .window(window)
        .centered()
        .run()
}

#[derive(Clone)]
pub enum Message {
    ServerTyped(String),
    Connect,
    LeaveServer,
    NameTyped(String),
    PasswordTyped(String),
    Keep(bool),
    SignIn,
    SignOut,
    Main,
    OpenSettings,
    CloseSettings,
    ChooseFolder,
    CheckAll,
    Open(String),
    Tick,
    Key(keyboard::Event),

    Server(Result<Box<ServerInfo>, String>),
    Updated(Box<ServerInfo>, Result<Option<PathBuf>, String>),
    Banners(Vec<Handle>),
    NextBanner,
    Checked(Result<(Arc<FileList>, Lacks), String>),
    Fetched(Result<(), String>),
    SignedIn(Result<Box<SignedIn>, Refused>),
    Folder(Option<PathBuf>),
}

/// What the game folder lacks.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Lacks {
    pub files: usize,
    pub bytes: u64,
    /// Nothing of the game is there yet.
    pub all: bool,
}

pub enum Files {
    Unknown,
    Checking,
    Lacking(Arc<FileList>, Lacks),
    Fetching,
    Ready,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Server,
    Files,
    SignIn,
}

/// Who is signed in.
struct Session {
    signed: SignedIn,
    since: Instant,
}

pub struct Launcher {
    agent: Agent,
    own: PathBuf,
    pub settings: Settings,
    pub server: Option<String>,
    pub typed_server: String,
    pub info: Option<ServerInfo>,
    pub asking: bool,
    /// Looking for a newer launcher, or fetching it.
    pub updating: bool,
    /// The banner's pictures, the one shown first.
    pub banners: VecDeque<Handle>,
    pub files: Files,
    pub progress: Arc<Progress>,
    pub name: String,
    pub password: String,
    pub signing_in: bool,
    session: Option<Session>,
    /// Starts the game as soon as the sign-in is there.
    then_play: bool,
    pub game: Option<Game>,
    /// What went wrong last, and where the window shows it.
    pub trouble: Option<(Place, String)>,
    pub settings_open: bool,
}

impl Launcher {
    fn boot() -> (Self, Task<Message>) {
        let own = settings::own_folder();
        play::sweep(&own);
        update::sweep();
        let settings = Settings::load(&own);
        let mut launcher = Self {
            agent: server::agent(),
            server: settings.server(),
            typed_server: String::new(),
            info: None,
            asking: false,
            updating: false,
            banners: VecDeque::new(),
            files: Files::Unknown,
            progress: Arc::default(),
            name: settings.name.clone(),
            password: String::new(),
            signing_in: false,
            session: None,
            then_play: false,
            game: None,
            trouble: None,
            settings_open: false,
            own,
            settings,
        };
        let task = launcher.ask_server();
        (launcher, task)
    }

    fn title(&self) -> String {
        match &self.info {
            Some(info) => format!("{} Launcher", info.name),
            None => "LibreTRV Launcher".to_owned(),
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        let turns = if self.banners.len() > 1 && self.game.is_none() {
            Subscription::run(|| ticks(8000)).map(|()| Message::NextBanner)
        } else {
            Subscription::none()
        };
        let ticks = if self.busy() {
            Subscription::run(|| ticks(100)).map(|()| Message::Tick)
        } else if self.game.is_some() {
            Subscription::run(|| ticks(1000)).map(|()| Message::Tick)
        } else {
            Subscription::none()
        };
        Subscription::batch([ticks, turns, keyboard::listen().map(Message::Key)])
    }

    pub fn folder(&self) -> PathBuf {
        self.settings.game_folder(&self.own)
    }

    pub fn busy(&self) -> bool {
        matches!(self.files, Files::Checking | Files::Fetching)
    }

    pub fn signed_in(&self) -> bool {
        let session = self.session.as_ref();
        session.is_some_and(|session| {
            session.signed.token.is_some() || session.since.elapsed() < SIGN_IN_LASTS
        })
    }

    pub fn player(&self) -> &str {
        self.session.as_ref().map_or(&self.settings.name, |session| &session.signed.name)
    }

    pub fn typed_both(&self) -> bool {
        !self.name.trim().is_empty() && !self.password.is_empty()
    }

    fn fail(&mut self, place: Place, why: String) -> Task<Message> {
        self.trouble = Some((place, why));
        Task::none()
    }

    fn save(&mut self) {
        if let Err(why) = self.settings.save(&self.own) {
            self.trouble = Some((Place::Files, why));
        }
    }

    fn ask_server(&mut self) -> Task<Message> {
        let Some(server) = self.server.clone() else {
            return operation::focus("server");
        };
        self.asking = true;
        self.trouble = None;
        let agent = self.agent.clone();
        work(move || Message::Server(server::info(&agent, &server).map(Box::new)))
    }

    fn check(&mut self, every: bool) -> Task<Message> {
        let Some(info) = &self.info else {
            return Task::none();
        };
        let folder = self.folder();
        let Some(base) = info.files.clone() else {
            if folder.join(play::EXE).is_file() {
                self.files = Files::Ready;
                return Task::none();
            }
            self.files = Files::Unknown;
            let why = "This server does not hand out the game's files. Choose the folder that has them in Settings.";
            return self.fail(Place::Files, why.into());
        };
        let build = info.build.clone();
        self.progress = Arc::default();
        self.files = Files::Checking;
        let (agent, progress) = (self.agent.clone(), Arc::clone(&self.progress));
        work(move || {
            let checked = files::list(&agent, &base, &build).and_then(|list| {
                let lacking = files::missing(&list, &folder, every, &progress)?;
                let lacks = Lacks {
                    files: lacking.len(),
                    bytes: lacking.iter().map(|file| file.size).sum(),
                    all: lacking.len() == list.files.len(),
                };
                Ok((Arc::new(list), lacks))
            });
            Message::Checked(checked)
        })
    }

    fn fetch(&mut self, list: Arc<FileList>) -> Task<Message> {
        let folder = self.folder();
        if let Err(why) = settings::may_hold_game(&folder) {
            return self.fail(Place::Files, why);
        }
        let Some(base) = self.info.as_ref().and_then(|info| info.files.clone()) else {
            return Task::none();
        };
        self.progress = Arc::default();
        self.trouble = None;
        self.files = Files::Fetching;
        let (agent, progress) = (self.agent.clone(), Arc::clone(&self.progress));
        work(move || {
            let fetched = files::missing(&list, &folder, false, &Progress::default())
                .and_then(|lacking| files::fetch(&agent, &base, &folder, &lacking, &progress));
            Message::Fetched(fetched)
        })
    }

    fn sign_in(&mut self) -> Task<Message> {
        let Some(info) = self.info.clone() else {
            return Task::none();
        };
        if self.signing_in || !self.typed_both() {
            return Task::none();
        }
        self.signing_in = true;
        self.trouble = None;
        let (name, mut password) = (self.name.trim().to_owned(), self.password.clone());
        let (agent, keep) = (self.agent.clone(), self.settings.keep);
        work(move || {
            let answer = play::sign_in(&agent, &info, &name, &password, keep);
            password.zeroize();
            Message::SignedIn(answer.map(Box::new))
        })
    }

    /// Signs in with the kept sign-in `token`.
    fn resume(&mut self, token: Zeroizing<String>) -> Task<Message> {
        let Some(info) = self.info.clone() else {
            return Task::none();
        };
        self.signing_in = true;
        let agent = self.agent.clone();
        work(move || {
            let answer = play::resume(&agent, &info, &token).map(|signed| {
                let token = Some(signed.token.unwrap_or(token));
                Box::new(SignedIn { token, ..signed })
            });
            Message::SignedIn(answer)
        })
    }

    fn sign_out(&mut self) -> Task<Message> {
        self.then_play = false;
        let token = self.session.take().and_then(|session| session.signed.token);
        if let (Some(token), Some(info)) = (token, self.info.clone()) {
            let agent = self.agent.clone();
            std::thread::spawn(move || play::sign_out(&agent, &info, &token));
            self.forget();
        }
        operation::focus("password")
    }

    fn forget(&mut self) {
        let server = self.server.as_deref().unwrap_or_default();
        if let Err(why) = kept::forget(server) {
            self.trouble = Some((Place::SignIn, why));
        }
    }

    /// Starts the game, on a new ticket when the sign-in is kept: a ticket holds only for the
    /// address it was asked from, and for some hours.
    fn play(&mut self) -> Task<Message> {
        let token = self.session.as_ref().and_then(|session| session.signed.token.clone());
        match token {
            Some(token) => {
                self.then_play = true;
                self.resume(token)
            }
            None => self.start(),
        }
    }

    fn start(&mut self) -> Task<Message> {
        let (Some(info), Some(session)) = (&self.info, &self.session) else {
            return Task::none();
        };
        match play::start(&self.folder(), &self.own, info, &session.signed.ticket) {
            Ok(game) => {
                self.trouble = None;
                self.game = Some(game);
                window::latest().and_then(|id| window::minimize(id, true))
            }
            Err(why) => self.fail(Place::Files, why),
        }
    }

    /// The main button, whatever it says.
    fn main(&mut self) -> Task<Message> {
        if self.asking || self.updating || self.signing_in || self.game.is_some() {
            return Task::none();
        }
        if self.info.is_none() {
            return self.ask_server();
        }
        match &self.files {
            Files::Checking => Task::none(),
            Files::Unknown => {
                self.trouble = None;
                self.check(false)
            }
            Files::Lacking(list, _) => {
                let list = Arc::clone(list);
                self.fetch(list)
            }
            Files::Fetching => {
                self.progress.stop.store(true, Ordering::Relaxed);
                Task::none()
            }
            Files::Ready if self.signed_in() => self.play(),
            Files::Ready => {
                self.then_play = true;
                self.sign_in()
            }
        }
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ServerTyped(typed) => self.typed_server = typed,
            Message::Connect => match server::address(&self.typed_server) {
                Ok(address) => {
                    self.server = Some(address);
                    return self.ask_server();
                }
                Err(why) => return self.fail(Place::Server, why),
            },
            Message::LeaveServer => return self.leave_server(),
            Message::NameTyped(typed) => self.name = typed,
            Message::PasswordTyped(typed) => {
                self.password.zeroize();
                self.password = typed;
            }
            Message::SignIn => return self.sign_in(),
            Message::Keep(keep) => {
                self.settings.keep = keep;
                self.save();
            }
            Message::SignOut => return self.sign_out(),
            Message::Main => return self.main(),
            Message::OpenSettings => self.settings_open = true,
            Message::CloseSettings => self.settings_open = false,
            Message::ChooseFolder => {
                let start = self.folder();
                return work(move || {
                    let picker = rfd::FileDialog::new().set_directory(start);
                    Message::Folder(picker.pick_folder())
                });
            }
            Message::CheckAll => {
                self.settings_open = false;
                self.trouble = None;
                return self.check(true);
            }
            Message::Open(url) => open(&url),
            Message::Tick => return self.tick(),
            Message::Key(event) => return self.key(&event),
            Message::Server(answer) => return self.server_answered(answer),
            Message::Updated(info, done) => return self.updated(*info, done),
            Message::Banners(pictures) => self.banners = pictures.into(),
            Message::NextBanner => self.banners.rotate_left(1.min(self.banners.len())),
            Message::Checked(Ok((_, lacks))) if lacks.files == 0 => self.files = Files::Ready,
            Message::Checked(Ok((list, lacks))) => self.files = Files::Lacking(list, lacks),
            Message::Checked(Err(why)) => {
                self.files = Files::Unknown;
                return self.fail(Place::Files, why);
            }
            Message::Fetched(Ok(())) => return self.check(false),
            Message::Fetched(Err(why)) => {
                let check = self.check(false);
                if why != files::STOPPED {
                    self.trouble = Some((Place::Files, why));
                }
                return check;
            }
            Message::SignedIn(answer) => return self.sign_in_answered(answer),
            Message::Folder(None) => {}
            Message::Folder(Some(folder)) => {
                if let Err(why) = settings::may_hold_game(&folder) {
                    return self.fail(Place::Files, why);
                }
                self.settings.folder = Some(folder);
                self.trouble = None;
                self.save();
                return self.check(false);
            }
        }
        Task::none()
    }

    fn server_answered(&mut self, answer: Result<Box<ServerInfo>, String>) -> Task<Message> {
        self.asking = false;
        let info = match answer {
            Ok(info) => *info,
            Err(why) => {
                self.trouble = Some((Place::Server, why));
                if self.settings.server().is_some() {
                    return Task::none();
                }
                self.server = None;
                return operation::focus("server");
            }
        };
        if self.settings.server().is_none() {
            self.settings.server.clone_from(&self.server);
            self.save();
        }
        let Some(base) = info.files.clone() else {
            return self.enter(info);
        };
        self.updating = true;
        let agent = self.agent.clone();
        work(move || Message::Updated(Box::new(info), update::run(&agent, &base)))
    }

    /// Goes on in the new launcher when there is one, before anything else has begun.
    fn updated(
        &mut self,
        info: ServerInfo,
        done: Result<Option<PathBuf>, String>,
    ) -> Task<Message> {
        self.updating = false;
        match done {
            Ok(Some(exe)) => match update::start(&exe) {
                Ok(()) => return iced::exit(),
                Err(error) => {
                    let why = format!("The updated launcher did not start: {error}.");
                    self.trouble = Some((Place::Server, why));
                }
            },
            Ok(None) => {}
            Err(why) => self.trouble = Some((Place::Server, why)),
        }
        self.enter(info)
    }

    fn enter(&mut self, info: ServerInfo) -> Task<Message> {
        let (agent, url) = (self.agent.clone(), info.banner.clone());
        let banner = url.map(|url| {
            work(move || {
                let pictures = server::pictures(&agent, &url);
                Message::Banners(pictures.iter().filter_map(|bytes| look::picture(bytes)).collect())
            })
        });
        self.info = Some(info);
        let kept = kept::load(self.server.as_deref().unwrap_or_default());
        let resume = kept.map_or_else(Task::none, |token| self.resume(token));
        let first = if self.name.is_empty() { "name" } else { "password" };
        let banner = banner.unwrap_or_else(Task::none);
        Task::batch([banner, resume, self.check(false), operation::focus(first)])
    }

    /// Forgets the typed server and its sign-in, and asks for another.
    fn leave_server(&mut self) -> Task<Message> {
        let _ = self.sign_out();
        self.settings.server = None;
        self.save();
        (self.server, self.info) = (None, None);
        self.banners.clear();
        self.files = Files::Unknown;
        self.settings_open = false;
        operation::focus("server")
    }

    fn sign_in_answered(&mut self, answer: Result<Box<SignedIn>, Refused>) -> Task<Message> {
        self.signing_in = false;
        let play = std::mem::take(&mut self.then_play);
        let signed = match answer {
            Ok(signed) => *signed,
            Err(refused) => {
                let why = match refused {
                    Refused::Failed(why) => why,
                    Refused::Told(why) => {
                        self.session = None;
                        self.forget();
                        why
                    }
                };
                return self.fail(Place::SignIn, why).chain(operation::focus("password"));
            }
        };
        self.password.zeroize();
        self.trouble = None;
        self.name = signed.name.clone();
        self.settings.name = signed.name.clone();
        self.save();
        if let Some(token) = &signed.token {
            let server = self.server.as_deref().unwrap_or_default();
            if let Err(why) = kept::save(server, token) {
                self.trouble = Some((Place::Files, why));
            }
        }
        self.session = Some(Session { signed, since: Instant::now() });
        if play && matches!(self.files, Files::Ready) {
            return self.start();
        }
        Task::none()
    }

    fn tick(&mut self) -> Task<Message> {
        let Some(game) = &mut self.game else {
            return Task::none();
        };
        if game.runs() {
            return Task::none();
        }
        let soon = game.age() < TOO_SOON;
        self.game = None;
        if soon {
            let why = "The game closed right after it started.";
            self.trouble = Some((Place::Files, why.into()));
        }
        window::latest().and_then(|id| window::minimize(id, false))
    }

    /// Keys that no field took: Tab moves between fields, Escape closes the settings, Enter
    /// presses the main button.
    fn key(&mut self, event: &keyboard::Event) -> Task<Message> {
        let keyboard::Event::KeyPressed { key: Key::Named(key), modifiers, .. } = event else {
            return Task::none();
        };
        match key {
            Named::Tab if modifiers.shift() => return operation::focus_previous(),
            Named::Tab => return operation::focus_next(),
            Named::Escape => self.settings_open = false,
            Named::Enter if !self.settings_open && !matches!(self.files, Files::Fetching) => {
                return self.main();
            }
            _ => {}
        }
        Task::none()
    }
}

impl Drop for Launcher {
    fn drop(&mut self) {
        self.progress.stop.store(true, Ordering::Relaxed);
        self.password.zeroize();
    }
}

/// Runs `job` on a thread of its own and brings its message back.
fn work(job: impl FnOnce() -> Message + Send + 'static) -> Task<Message> {
    let (say, told) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = say.send(job());
    });
    Task::future(async { told.await.ok() }).and_then(Task::done)
}

fn ticks(every: u64) -> impl iced::futures::Stream<Item = ()> {
    iced::stream::channel(1, async move |mut tick: mpsc::Sender<()>| {
        std::thread::spawn(move || {
            while !tick.is_closed() {
                std::thread::sleep(Duration::from_millis(every));
                let _ = tick.try_send(());
            }
        });
        std::future::pending::<()>().await;
    })
}

/// Opens `url` in the browser.
fn open(url: &str) {
    if server::secure(url).is_ok() {
        let _ = std::process::Command::new("explorer.exe").arg(url).spawn();
    }
}
