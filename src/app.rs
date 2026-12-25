//! What the launcher knows and does. Everything slow runs on a thread of its own and comes back
//! as a message; `view` draws the state.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use iced::futures::channel::{mpsc, oneshot};
use iced::keyboard::{self, Key, key::Named};
use iced::widget::image::Handle;
use iced::widget::operation::{self, AbsoluteOffset};
use iced::{Point, Size, Subscription, Task, Theme, window};
use ureq::Agent;
use zeroize::{Zeroize, Zeroizing};

use crate::account;
use crate::ahead::{self, Ahead};
use crate::assign::{self, Assign, Whose};
use crate::discord::{self, Discord};
use crate::files::{self, FileList, Progress};
use crate::log::{self, Log};
use crate::mods::{self, Mods};
use crate::play::{self, Game, Refused, SignedIn};
use crate::rules::{self, Broken};
use crate::seasons::{self, Pick, Season};
use crate::server::{self, ServerInfo};
use crate::settings::{self, Settings, Shade, TextSize};
use crate::shots::{self, Shots};
use crate::texts::{self, Language};
use crate::{
    VERSION, apart, bug, home, kept, keys, link, look, moving, one, pc, share, update, view,
};

/// A sign-in is good for 12 hours on the server; the launcher asks again a little before.
const SIGN_IN_LASTS: Duration = Duration::from_secs(11 * 3600);

/// A game that ends sooner than this did not start properly.
const TOO_SOON: Duration = Duration::from_secs(20);

/// How long the server's last answer is good for when the window gets the focus.
const STALE: Duration = Duration::from_secs(5 * 60);

pub fn run() -> iced::Result {
    let settings = Settings::load(&settings::own_folder());
    let window = first_window(&settings);
    // Read once: a damaged file is put aside by the first look at it.
    let settings = std::cell::Cell::new(Some(settings));
    let boot = move || {
        let settings = settings.take();
        Launcher::boot(settings.unwrap_or_else(|| Settings::load(&settings::own_folder())))
    };
    iced::application(boot, Launcher::update, view::view)
        .title(Launcher::title)
        .theme(|launcher: &Launcher| launcher.theme.clone())
        .scale_factor(|launcher| launcher.settings.text.factor())
        .subscription(Launcher::subscription)
        .default_font(look::FONT)
        .window(window)
        .run()
}

const FIRST_PLACE: settings::Place =
    settings::Place { at: None, size: (1000.0, 640.0), maximized: false };

/// The window as it was left, or in the middle of the screen.
fn first_window(settings: &Settings) -> window::Settings {
    let factor = settings.text.factor();
    let place = settings.place;
    let (width, height) = place.unwrap_or(FIRST_PLACE).size;
    let least = least_size(settings.text);
    let size = Size::new(width.max(least.width), height.max(least.height));
    let at = place.and_then(|place| place.at);
    window::Settings {
        // iced draws the size larger by the factor, and takes the rest as it is.
        size: Size::new(size.width / factor, size.height / factor),
        min_size: Some(least),
        position: at.map_or(window::Position::Centered, |(x, y)| {
            window::Position::Specific(Point::new(x, y))
        }),
        maximized: place.is_some_and(|place| place.maximized),
        exit_on_close_request: false,
        icon: look::icon(),
        ..window::Settings::default()
    }
}

/// The smallest window that shows everything. A small screen has to have room for it.
fn least_size(text: TextSize) -> Size {
    let height: f32 = if text == TextSize::Normal { 580.0 } else { 640.0 };
    Size::new(820.0 * text.factor(), height)
}

#[derive(Clone)]
pub enum Message {
    ServerTyped(String),
    Connect,
    LeaveServer,
    /// Opens the server at this address.
    OpenServer(String),
    AddServer(bool),
    NameTyped(String),
    PasswordTyped(String),
    CodeTyped(String),
    MailAgain,
    Keep(bool),
    SignIn,
    Play(String),
    SignOut(String),
    AddAccount,
    /// Opens the page of the website that makes an account.
    SignUp(String),
    /// Shows the login name of an account, or hides it again.
    Reveal(String),
    RevealTyped,
    /// Starts the game of an account without any mods, once.
    PlayBare(String),
    /// The In-Game Name of the account with this login name.
    Shown(String, String, Option<String>),
    ShowAccounts,
    Called,
    Main,
    OpenSettings,
    ShowMods(bool),
    ShowShots,
    /// Whether the account starts with the others that are picked.
    Together(String, bool),
    PlayTogether,
    Discord(bool),
    /// Whether the next build is downloaded ahead.
    Ahead(bool),
    /// The download ahead with this progress ended.
    AheadEnded(Arc<Progress>, Result<(), String>),
    Arrange,
    Arranged(Result<(), String>),
    Shots(shots::Message),
    Account(account::Message),
    /// Shows the mods of an account, or the shared ones.
    ModsOf(Option<String>),
    /// Asks for mod files to add.
    PickFiles,
    /// Files to add, picked or dropped on the window.
    Files(Vec<PathBuf>),
    /// Asks which accounts have the mod with this path.
    AssignMod(String),
    AssignTo(Whose),
    Assign,
    AssignEnd,
    Assigned(Vec<String>, Result<(), String>),
    /// Gives an account mods of its own, or puts it back on the shared ones.
    OwnMods(String, bool),
    Parted(String, Result<(), String>),
    Mods(mods::Message),
    Link(link::Message),
    Bug(bug::Message),
    Home(home::Message),
    CloseSettings,
    ChooseFolder,
    CheckAll,
    Open(String),
    CopyDetails,
    Tick,
    Key(keyboard::Event),
    Shade(Shade),
    Text(TextSize),
    /// The language picked, or none for the one of Windows.
    Language(Option<Language>),
    Theme(Pick),
    Unfocused,
    /// Makes the window large enough for the text.
    Fit,
    Placed(Point),
    Sized(Size),
    /// The screens there are, once the window is where it was.
    Screens(Result<Vec<iced::Rectangle>, String>),
    Close(window::Id),
    Closing(bool),

    Server(Result<Box<ServerInfo>, String>),
    /// Time to see whether there is something new.
    Watch,
    Focused,
    /// What the server at this address says while the launcher is open, and a newer launcher.
    Looked(String, Result<Box<ServerInfo>, String>, Result<Option<String>, String>),
    UpdateLauncher,
    LauncherUpdated(Result<Option<PathBuf>, String>),
    Updated(Box<ServerInfo>, Result<Option<PathBuf>, String>),
    Banners(String, Vec<Handle>),
    NextBanner,
    Checked(Result<(Arc<FileList>, Lacks), String>),
    Fetched(Result<(), String>),
    SignedIn(Result<Box<SignedIn>, Refused>),
    /// What of the mods in the folder broke a rule of the server, before the account's game starts.
    ModsChecked(Box<SignedIn>, PathBuf, Result<(Vec<Broken>, Option<String>), String>),
    Folder(Option<PathBuf>),
    /// Moves the game to the folder asked about, or uses that folder without the game.
    MoveTo(bool),
    MoveEnd,
    /// The game moved from the first folder to the second; true when the first is still there.
    Moved(PathBuf, PathBuf, Result<bool, String>),
    OldGone(Result<(), String>),
}

/// What the game folder lacks.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Lacks {
    pub files: usize,
    pub bytes: u64,
    /// Nothing of the game is there yet.
    pub all: bool,
    /// How many files of an earlier build were removed.
    pub removed: usize,
}

pub enum Files {
    Unknown,
    Checking,
    Lacking(Arc<FileList>, Lacks),
    Fetching,
    /// The game is on its way to another folder.
    Moving,
    Ready,
}

/// The question whether the game goes along to another folder.
pub struct Move {
    pub to: PathBuf,
    /// Why it cannot.
    pub why: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Place {
    Server,
    Files,
    SignIn,
}

/// A sign-in that is not kept, for as long as the launcher runs.
struct Session {
    signed: SignedIn,
    since: Instant,
}

/// What goes on at a server while another one is open.
#[derive(Default)]
struct Away {
    info: Option<ServerInfo>,
    games: Vec<Game>,
    passing: Vec<Session>,
}

pub struct Launcher {
    agent: Agent,
    own: PathBuf,
    log: Log,
    pub settings: Settings,
    pub theme: Theme,
    /// Whether Windows shows apps in light colours.
    windows_light: bool,
    /// Whether Windows asks for less motion.
    still: bool,
    /// The window as it is now. A maximized one is not told apart until it closes.
    placed: Option<settings::Place>,
    unfocused: bool,
    pub season: Option<&'static Season>,
    pub light: bool,
    pub server: Option<String>,
    pub typed_server: String,
    /// The window asks for the address of one more server.
    pub adding_server: bool,
    /// The servers that are not open, by address.
    away: BTreeMap<String, Away>,
    pub info: Option<ServerInfo>,
    pub asking: bool,
    /// Looking for a newer launcher, or fetching it.
    pub updating: bool,
    /// The version of a newer launcher, found while this one is open.
    pub newer: Option<String>,
    /// When the server was asked last.
    asked: Instant,
    /// The banner's pictures, the one shown first.
    pub banners: VecDeque<Handle>,
    pub files: Files,
    pub progress: Arc<Progress>,
    pub ahead: Ahead,
    pub name: String,
    /// The name in the form came from the launcher and is not to be read off the screen.
    pub name_hidden: bool,
    /// The accounts whose login names are shown.
    pub revealed: BTreeSet<String>,
    pub password: String,
    /// The code typed after the password.
    pub code: String,
    /// The account asks for a code; whether it is mailed.
    pub asks_code: Option<bool>,
    /// What the server said when it asked.
    pub code_ask: String,
    pub signing_in: bool,
    /// The mods are being checked against the server's rules, before a game starts.
    pub checking_mods: bool,
    passing: Vec<Session>,
    /// The account whose kept sign-in is being used right now.
    pub resuming: Option<String>,
    /// The website was opened to make an account, which then signs in here.
    pub signing_up: bool,
    /// The sign-in form is open though there are accounts.
    adding: bool,
    /// Starts the game as soon as the sign-in is there.
    then_play: bool,
    pub games: Vec<Game>,
    discord: Discord,
    /// The account whose game crashed last.
    pub crashed: Option<String>,
    /// The next start has no mods.
    bare: bool,
    /// How much was downloaded when, over the last seconds.
    pace: VecDeque<(Instant, u64)>,
    /// What went wrong last, and where the window shows it.
    pub trouble: Option<(Place, String)>,
    pub settings_open: bool,
    /// The details for a help request were just copied.
    pub copied: bool,
    pub moving: Option<Move>,
    /// What a web page wants, over everything else.
    pub link: Option<link::Page>,
    pub bug: bug::Page,
    pub mods_open: bool,
    pub home: home::Home,
    pub shots: Shots,
    pub account: account::Page,
    /// The accounts that still have to start, one after the other.
    queue: VecDeque<String>,
    /// Whether the windows are arranged once the last of them has started.
    then_arrange: bool,
    pub mods: Mods,
    /// The account whose mods the Mods tab shows; none for the shared ones.
    pub mods_of: Option<String>,
    pub assign: Option<Assign>,
    /// An account's own mods are being set up.
    pub parting: bool,
}

impl Launcher {
    fn boot(settings: Settings) -> (Self, Task<Message>) {
        let own = settings::own_folder();
        play::sweep(&own);
        update::sweep();
        let mut launcher = Self::with(own, settings);
        launcher.say(&format!("Launcher {VERSION} started."));
        let task = launcher.ask_server();
        let linked = launcher.take_link();
        if launcher.settings.damaged {
            let why = t!("app.the_launchers_settings_were_damaged_so");
            launcher.trouble = Some((Place::Files, why.into()));
            launcher.log.error(why, &[]);
        }
        let placed = launcher.settings.place.is_some_and(|place| place.at.is_some());
        let screens = placed.then(|| work(|| Message::Screens(pc::screens())));
        let task = Task::batch([task, linked, screens.unwrap_or_else(Task::none)]);
        (launcher, task)
    }

    #[cfg(test)]
    fn new(own: PathBuf) -> Self {
        let settings = Settings::load(&own);
        Self::with(own, settings)
    }

    fn with(own: PathBuf, settings: Settings) -> Self {
        let mut launcher = Self::plain(own, settings);
        launcher.see_windows();
        launcher
    }

    fn plain(own: PathBuf, settings: Settings) -> Self {
        let server = settings.server();
        let mut games = Vec::new();
        let mut away: BTreeMap<String, Away> = BTreeMap::new();
        for (address, game) in play::running(&own) {
            if address.is_empty() || Some(&address) == server.as_ref() {
                games.push(game);
            } else {
                away.entry(address).or_default().games.push(game);
            }
        }
        Self {
            theme: look::theme(&look::DARK),
            windows_light: false,
            still: false,
            placed: settings.place,
            unfocused: false,
            season: None,
            light: false,
            agent: server::agent(),
            server,
            typed_server: String::new(),
            adding_server: false,
            away,
            info: None,
            asking: false,
            updating: false,
            newer: None,
            asked: Instant::now(),
            banners: VecDeque::new(),
            files: Files::Unknown,
            progress: Arc::default(),
            ahead: Ahead::default(),
            name: settings.name.clone(),
            name_hidden: !settings.name.is_empty(),
            revealed: BTreeSet::new(),
            password: String::new(),
            code: String::new(),
            asks_code: None,
            code_ask: String::new(),
            signing_in: false,
            checking_mods: false,
            passing: Vec::new(),
            resuming: None,
            signing_up: false,
            adding: false,
            then_play: false,
            discord: Discord::default(),
            games,
            crashed: None,
            bare: false,
            pace: VecDeque::new(),
            trouble: None,
            settings_open: false,
            copied: false,
            moving: None,
            link: None,
            bug: bug::Page::default(),
            mods_open: false,
            home: home::Home::default(),
            shots: Shots::default(),
            account: account::Page::default(),
            queue: VecDeque::new(),
            then_arrange: false,
            mods: Mods::new(),
            mods_of: None,
            assign: None,
            parting: false,
            log: Log::new(&own),
            own,
            settings,
        }
    }

    fn title(&self) -> String {
        match &self.info {
            Some(info) => t!("app.title", name = info.name),
            None => "LibreTRV Launcher".to_owned(),
        }
    }

    fn subscription(&self) -> Subscription<Message> {
        let turns = if self.banners.len() > 1 && self.games.is_empty() {
            Subscription::run(|| ticks(8000)).map(|()| Message::NextBanner)
        } else {
            Subscription::none()
        };
        let watch = Subscription::run(|| ticks(10_000)).map(|()| Message::Watch);
        let ticks = if self.busy() {
            Subscription::run(|| ticks(100)).map(|()| Message::Tick)
        } else if self.plays_any() || self.ahead.state == ahead::State::Getting {
            Subscription::run(|| ticks(1000)).map(|()| Message::Tick)
        } else {
            Subscription::none()
        };
        let calls = Subscription::run(one::calls).map(|()| Message::Called);
        let dropped = iced::event::listen_with(|event, _, _| match event {
            iced::Event::Window(window::Event::FileDropped(path)) => {
                Some(Message::Files(vec![path]))
            }
            iced::Event::Window(window::Event::Focused) => Some(Message::Focused),
            iced::Event::Window(window::Event::Unfocused) => Some(Message::Unfocused),
            iced::Event::Window(window::Event::Moved(at)) => Some(Message::Placed(at)),
            iced::Event::Window(window::Event::Resized(size)) => Some(Message::Sized(size)),
            _ => None,
        });
        let keys = keyboard::listen().map(Message::Key);
        let close = window::close_requests().map(Message::Close);
        Subscription::batch([ticks, turns, calls, keys, dropped, watch, close])
    }

    /// Takes over what Windows' settings say about colours.
    fn see_windows(&mut self) {
        self.windows_light = pc::is_light();
        self.still = pc::reduces_motion();
        self.paint();
    }

    fn paint(&mut self) {
        let light = match self.settings.shade {
            Shade::Dark => false,
            Shade::Light => true,
            Shade::Windows => self.windows_light,
        };
        let server = self.info.as_ref().and_then(|info| info.theme.as_deref());
        let season = self.settings.theme.season(server, chrono::Utc::now());
        let colours = match season {
            Some(season) => season.colours(light),
            None if light => look::LIGHT,
            None => look::DARK,
        };
        (self.season, self.light) = (season, light);
        self.theme = look::theme(&colours);
    }

    /// Whether what falls over the banner moves: not while a game runs, when another window is in
    /// front, or when Windows asks for less motion.
    pub fn moves(&self) -> bool {
        !self.still
            && !self.unfocused
            && self.games.is_empty()
            && !self.settings_open
            && !self.bug.open
    }

    /// The window's place now, to write down when it closes.
    fn place(&mut self) -> &mut settings::Place {
        self.placed.get_or_insert(FIRST_PLACE)
    }

    pub fn folder(&self) -> PathBuf {
        self.settings.game_folder(&self.own)
    }

    pub fn has_own_mods(&self, name: &str) -> bool {
        self.settings.has_own_mods(self.server.as_deref().unwrap_or_default(), name)
    }

    /// Whether the account on the Mods tab still plays with the shared mods.
    pub fn shares_mods(&self) -> bool {
        self.mods_of.as_ref().is_some_and(|name| !self.has_own_mods(name))
    }

    fn open_mods(&mut self) -> Task<Message> {
        let folder = self.folder();
        if self.mods_of.as_ref().is_some_and(|name| !self.accounts().contains(&name.as_str())) {
            self.mods_of = None;
        }
        if !folder.join(play::EXE).is_file() || self.shares_mods() {
            return Task::none();
        }
        let folder = match &self.mods_of {
            Some(name) => apart::folder(&folder, name),
            None => folder,
        };
        self.mods.rules =
            self.info.as_ref().map_or_else(Arc::default, |info| Arc::clone(&info.banned_mods.all));
        self.mods.open(folder)
    }

    fn add_files(&mut self, files: Vec<PathBuf>) {
        if files.is_empty() || !self.folder().join(play::EXE).is_file() {
            return;
        }
        let fits = |file: &PathBuf| assign::name(file).is_some() || assign::is_pack(file);
        let (files, others): (Vec<_>, Vec<_>) =
            files.into_iter().partition(|file| file.is_file() && fits(file));
        self.mods_open = true;
        (self.shots.open, self.home.open) = (false, false);
        self.account.hide();
        self.mods.trouble =
            (!others.is_empty()).then(|| t!("app.only_tmod_zip_and_tpack_files").into());
        if files.is_empty() {
            return;
        }
        match &mut self.assign {
            Some(asked) if asked.new && !asked.working => asked.files.extend(files),
            Some(asked) if asked.working => {}
            asked => {
                let place = self.mods_of.clone();
                *asked = Some(Assign {
                    files,
                    new: true,
                    picked: [place].into(),
                    had: BTreeSet::new(),
                    working: false,
                });
            }
        }
    }

    fn assign_mod(&mut self, path: String) {
        self.mods.trouble = None;
        let own = self.accounts().into_iter().filter(|name| self.has_own_mods(name));
        let places = std::iter::once(None).chain(own.map(|name| Some(name.to_owned())));
        let file = PathBuf::from(path);
        let had = assign::having(&self.folder(), &file, places);
        let picked = had.clone();
        self.assign = Some(Assign { files: vec![file], new: false, picked, had, working: false });
    }

    fn assign(&mut self) -> Task<Message> {
        let game = self.folder();
        let own: BTreeSet<Whose> = self
            .accounts()
            .into_iter()
            .filter(|name| self.has_own_mods(name))
            .map(|name| Some(name.to_owned()))
            .collect();
        let Some(asked) = self.assign.as_mut().filter(|asked| !asked.working) else {
            return Task::none();
        };
        if asked.picked.is_empty() {
            return Task::none();
        }
        asked.working = true;
        self.mods.trouble = None;
        let shared = asked.picked.contains(&None);
        // An account on the shared mods has whatever they have.
        let add: Vec<Whose> = asked
            .picked
            .difference(&asked.had)
            .filter(|&place| place.is_none() || own.contains(place) || !shared)
            .cloned()
            .collect();
        let part = add.iter().filter(|place| !own.contains(place)).flatten().cloned().collect();
        let job = assign::Job {
            game,
            files: asked.files.clone(),
            part,
            add,
            remove: asked.had.difference(&asked.picked).cloned().collect(),
        };
        work(move || {
            let (parted, done) = assign::apply(&job);
            Message::Assigned(parted, done)
        })
    }

    /// The game folder that the account `name` plays from.
    fn folder_of(&self, name: &str) -> Result<PathBuf, String> {
        let game = self.folder();
        if self.has_own_mods(name) && game.join(play::EXE).is_file() {
            return apart::prepare(&game, name);
        }
        Ok(game)
    }

    pub fn busy(&self) -> bool {
        matches!(self.files, Files::Checking | Files::Fetching | Files::Moving)
    }

    /// Bytes a second and seconds left of the download, once they can be told.
    pub fn speed(&self) -> Option<(u64, u64)> {
        let (first, last) = (self.pace.front()?, self.pace.back()?);
        let time = last.0.duration_since(first.0).as_secs_f64();
        let speed = last.1.saturating_sub(first.1) as f64 / time;
        if time < 2.0 || speed < 1.0 {
            return None;
        }
        let left = self.progress.total.load(Ordering::Relaxed).saturating_sub(last.1);
        Some((speed as u64, (left as f64 / speed).ceil() as u64))
    }

    fn measure(&mut self) {
        let now = Instant::now();
        let recent = self.pace.back().is_some_and(|(at, _)| now - *at < Duration::from_millis(500));
        if matches!(self.files, Files::Fetching) && !recent {
            self.pace.push_back((now, self.progress.done.load(Ordering::Relaxed)));
            if self.pace.len() > 20 {
                self.pace.pop_front();
            }
        }
    }

    pub fn typed_both(&self) -> bool {
        let code = self.asks_code.is_none() || !self.code.trim().is_empty();
        !self.name.trim().is_empty() && !self.password.is_empty() && code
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
        self.asked = Instant::now();
        self.trouble = None;
        let agent = self.agent.clone();
        work(move || Message::Server(server::info(&agent, &server).map(Box::new)))
    }

    /// Asks the server for news once its last answer is `old`.
    fn look(&mut self, old: Duration) -> Task<Message> {
        let quiet = self.asking || self.updating || self.info.is_none();
        let Some(server) = self.server.clone().filter(|_| !quiet) else {
            return Task::none();
        };
        if self.asked.elapsed() < old {
            return Task::none();
        }
        self.asked = Instant::now();
        let agent = self.agent.clone();
        work(move || {
            let info = server::info(&agent, &server);
            let base = info.as_ref().ok().and_then(|info| info.files.as_deref());
            let newer = base.map_or(Ok(None), |base| update::version(&agent, base));
            Message::Looked(server, info.map(Box::new), newer)
        })
    }

    /// Takes what is new; a running game goes on as it is.
    fn looked(
        &mut self,
        server: &str,
        answer: Result<Box<ServerInfo>, String>,
        newer: Result<Option<String>, String>,
    ) -> Task<Message> {
        if self.server.as_deref() != Some(server) || self.asking || self.updating {
            return Task::none();
        }
        let info = match answer {
            Ok(info) => *info,
            Err(why) => {
                self.say(&format!("Nothing new: {why}"));
                return Task::none();
            }
        };
        match newer {
            Ok(newer) => self.newer = newer,
            Err(why) => self.say(&why),
        }
        let Some(before) =
            self.info.replace(info).filter(|before| Some(before) != self.info.as_ref())
        else {
            return Task::none();
        };
        let info = self.info.as_ref().expect("it was just put there");
        let new_build = info.build != before.build || info.files != before.files;
        let banner =
            if info.banner == before.banner { Task::none() } else { self.fetch_banner(info) };
        if !new_build {
            return banner;
        }
        self.say(&format!("The server plays build {} now.", info.build));
        // A download or check under way looks at the build again when it ends.
        let check = if self.busy() { Task::none() } else { self.check(false) };
        Task::batch([banner, check])
    }

    fn fetch_banner(&self, info: &ServerInfo) -> Task<Message> {
        let (agent, server) = (self.agent.clone(), self.server.clone().unwrap_or_default());
        let Some(url) = info.banner.clone() else {
            return Task::done(Message::Banners(server, Vec::new()));
        };
        work(move || {
            let pictures = server::pictures(&agent, &url);
            Message::Banners(
                server,
                pictures.iter().filter_map(|bytes| look::picture(bytes)).collect(),
            )
        })
    }

    fn update_launcher(&mut self) -> Task<Message> {
        let base = self.info.as_ref().and_then(|info| info.files.clone());
        let Some(base) = base.filter(|_| !self.busy() && !self.updating && !self.signing_in) else {
            return Task::none();
        };
        self.updating = true;
        self.trouble = None;
        let agent = self.agent.clone();
        work(move || Message::LauncherUpdated(update::run(&agent, &base)))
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
            let why = t!("app.this_server_does_not_hand_out");
            return self.fail(Place::Files, why.into());
        };
        let build = info.build.clone();
        let (free, default) = (self.games.is_empty(), self.settings.is_default(&self.own, &folder));
        self.progress = Arc::default();
        self.files = Files::Checking;
        let (agent, progress) = (self.agent.clone(), Arc::clone(&self.progress));
        work(move || {
            let look = |list: FileList| {
                let lacking = files::missing(&list, &folder, every, &progress)?;
                if default {
                    files::adopt(&folder);
                }
                let tidy = lacking.is_empty() && free;
                let lacks = Lacks {
                    removed: if tidy { files::tidy(&list, &folder) } else { 0 },
                    files: lacking.len(),
                    bytes: ahead::left(&folder, &lacking),
                    all: lacking.len() == list.files.len(),
                };
                Ok((Arc::new(list), lacks))
            };
            let checked = match files::list(&agent, &base, &build) {
                Ok(list) => {
                    let checked = look(list);
                    if let Ok((list, _)) = &checked {
                        files::keep_list(&folder, list);
                    }
                    checked
                }
                // A whole game plays without the host of its files.
                Err(why) => match files::kept_list(&folder, &build).map(look) {
                    Some(Ok((list, lacks))) if lacks.files == 0 => Ok((list, lacks)),
                    _ => Err(why),
                },
            };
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
        self.pace.clear();
        self.files = Files::Fetching;
        let (agent, progress) = (self.agent.clone(), Arc::clone(&self.progress));
        self.ahead.reset();
        let lock = Arc::clone(&self.ahead.alone);
        work(move || {
            let fetched =
                files::missing(&list, &folder, false, &Progress::default()).and_then(|lacking| {
                    if let Some(_held) = ahead::alone(&lock) {
                        ahead::take(&folder, &lacking);
                    }
                    files::fits(&folder, &lacking)?;
                    files::fetch(&agent, &base, &folder, &lacking, &progress)
                });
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
        self.send_sign_in(info)
    }

    fn send_sign_in(&mut self, info: ServerInfo) -> Task<Message> {
        self.signing_in = true;
        self.trouble = None;
        let (name, mut password) = (self.name.trim().to_owned(), self.password.clone());
        let code = std::mem::take(&mut self.code);
        let (agent, keep) = (self.agent.clone(), self.settings.keep);
        work(move || {
            let answer = play::sign_in(&agent, &info, &name, &password, code.trim(), keep);
            password.zeroize();
            Message::SignedIn(answer.map(Box::new))
        })
    }

    /// Signs in to the account `name` with its kept sign-in `token`.
    fn resume(&mut self, name: String, token: Zeroizing<String>) -> Task<Message> {
        let Some(info) = self.info.clone() else {
            return Task::none();
        };
        self.signing_in = true;
        self.resuming = Some(name);
        let agent = self.agent.clone();
        work(move || {
            let answer = play::resume(&agent, &info, &token).map(|signed| {
                let token = Some(signed.token.unwrap_or(token));
                Box::new(SignedIn { token, ..signed })
            });
            Message::SignedIn(answer)
        })
    }

    /// Forgets the sign-in of the account `name`, here and on the server.
    fn sign_out(&mut self, name: &str) {
        self.trouble = None;
        self.passing.retain(|session| session.signed.name != name);
        if self.account.of.as_deref() == Some(name) {
            self.account.leave(&self.agent, self.info.as_ref());
        }
        let token = kept::load(self.server.as_deref().unwrap_or_default(), name);
        if let (Some(token), Some(info)) = (token, self.info.clone()) {
            let agent = self.agent.clone();
            std::thread::spawn(move || play::sign_out(&agent, &info, &token));
        }
        self.forget(name);
    }

    fn account_page(&mut self, message: account::Message) -> Task<Message> {
        let (Some(server), Some(info)) = (self.server.clone(), self.info.clone()) else {
            return Task::none();
        };
        if matches!(message, account::Message::Show) {
            self.mods_open = false;
            (self.shots.open, self.home.open) = (false, false);
            let known: Vec<String> = self.accounts().into_iter().map(str::to_owned).collect();
            let known: Vec<&str> = known.iter().map(String::as_str).collect();
            let chosen = self.chosen().map(str::to_owned);
            let agent = self.agent.clone();
            return self.account.show(chosen.as_deref(), &known, &agent, &info, &server);
        }
        // A sign-in on its way would use the one that is about to end.
        if matches!(message, account::Message::Do(act) if act.ends_sign_ins()) && self.signing_in {
            return Task::none();
        }
        let more = match &message {
            account::Message::Replied(reply) => {
                let more = self.settle(reply);
                more.filter(|_| reply.whom == self.account.whom(&server))
            }
            _ => None,
        };
        let task = self.account.update(message, &self.agent, &info, &server);
        if let (Some(more), Some(said)) = (more, &mut self.account.said) {
            said.push(' ');
            said.push_str(&more);
        }
        task
    }

    /// Takes over what the account page did to the account: its new name, and the kept sign-in in
    /// place of the one that ended. Returns what the player has to know about it.
    fn settle(&mut self, reply: &account::Reply) -> Option<String> {
        let answer = match &reply.answer {
            Ok(answer) => answer,
            Err(_) => return None,
        };
        let (server, name) = (reply.whom.server.as_str(), reply.whom.name.as_str());
        self.say(&format!("Account page: {:?}, {:.20}.", reply.act, answer.outcome()));
        if !answer.is_done() {
            return None;
        }
        if let Some(about) = &answer.account {
            for session in self.passing.iter_mut().filter(|session| session.signed.name == name) {
                session.signed.shown.clone_from(&about.name);
            }
            if self.settings.shown(server, name) != about.name.as_deref() {
                self.settings.set_shown(server, name, about.name.clone());
                self.save();
            }
        }
        if reply.act == account::Act::End {
            let own = reply.ended.is_some() && reply.ended == reply.kept;
            return own.then(|| {
                self.drop_kept(server, name);
                t!("app.sign_in_again_to_play").to_owned()
            });
        }
        if !reply.act.ends_sign_ins() {
            return None;
        }
        let passing = self.passing.len();
        self.passing.retain(|session| session.signed.name != name);
        if !reply.had_token {
            let ended = self.passing.len() < passing;
            return ended.then(|| t!("app.sign_in_again_to_play").to_owned());
        }
        let kept = match &answer.token {
            Some(token) => kept::save(server, name, token),
            None => Err(String::new()),
        };
        let Err(why) = kept else {
            return Some(t!("app.this_launcher_stays_signed_in").to_owned());
        };
        self.drop_kept(server, name);
        Some(format!("{why} {}", t!("app.sign_in_again_to_play")).trim_start().to_owned())
    }

    /// Forgets the kept sign-in of `name`, which the server ended.
    fn drop_kept(&mut self, server: &str, name: &str) {
        let _ = kept::forget(server, name);
        self.settings.drop_account(server, name);
        self.save();
        if self.accounts().is_empty() {
            self.name = name.to_owned();
            self.name_hidden = true;
        }
    }

    fn end_code(&mut self) {
        self.password.zeroize();
        self.code.zeroize();
        self.asks_code = None;
    }

    fn forget(&mut self, name: &str) {
        let server = self.server.clone().unwrap_or_default();
        self.settings.drop_account(&server, name);
        self.save();
        if let Err(why) = kept::forget(&server, name) {
            self.trouble = Some((Place::SignIn, why));
        }
    }

    /// The accounts that are signed in or in the game.
    pub fn accounts(&self) -> Vec<&str> {
        let kept = self.settings.accounts(self.server.as_deref().unwrap_or_default());
        let good = self.passing.iter().filter(|session| session.since.elapsed() < SIGN_IN_LASTS);
        let passing = good.map(|session| session.signed.name.as_str());
        let playing = self.games.iter().map(|game| game.name.as_str());
        let mut names: Vec<&str> = Vec::new();
        for name in kept.chain(passing).chain(playing) {
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    }

    /// What the window calls the account `name`: its In-Game Name, never its login name.
    pub fn label(&self, name: &str) -> String {
        let passing = self.passing.iter().find(|session| session.signed.name == name);
        let kept = self.settings.shown(self.server.as_deref().unwrap_or_default(), name);
        if let Some(shown) = kept.or_else(|| passing?.signed.shown.as_deref()) {
            return shown.to_owned();
        }
        let at = self.accounts().iter().position(|account| *account == name);
        at.map_or_else(|| t!("app.account").to_owned(), |at| t!("app.account_number", at = at + 1))
    }

    /// Asks for the In-Game Names of the kept accounts that have none yet.
    fn ask_shown(&self) -> Task<Message> {
        let (Some(server), Some(info)) = (&self.server, &self.info) else {
            return Task::none();
        };
        let unknown = self.settings.accounts(server);
        let unknown = unknown.filter(|name| self.settings.shown(server, name).is_none());
        Task::batch(unknown.map(|name| {
            let (server, name) = (server.clone(), name.to_owned());
            let (agent, info) = (self.agent.clone(), info.clone());
            work(move || {
                let token = kept::load(&server, &name);
                let signed = token.and_then(|token| play::resume(&agent, &info, &token).ok());
                Message::Shown(server, name, signed.and_then(|signed| signed.shown))
            })
        }))
    }

    /// Whether the window asks for a name and password, not for one of the accounts.
    pub fn asks_name(&self) -> bool {
        self.adding || self.accounts().is_empty()
    }

    /// Where the server's public API is.
    pub fn api(&self) -> Option<&str> {
        self.info.as_ref()?.api.as_deref()
    }

    /// Whether the Home tab is shown. It goes when the server names no API any more.
    /// Whether the server has anything for the Home tab.
    pub fn has_home(&self) -> bool {
        self.api().is_some() || self.info.as_ref().is_some_and(|info| !info.news.is_empty())
    }

    pub fn at_home(&self) -> bool {
        self.home.open && self.has_home()
    }

    /// Asks what is going on, for the Home tab.
    fn look_around(&mut self, now: bool) -> Task<Message> {
        let api = self.api().map(str::to_owned).filter(|_| self.home.open);
        api.map_or_else(Task::none, |api| self.home.look(&self.agent, &api, now))
    }

    /// Whether the player comes back from making an account and has not typed its name yet.
    fn awaits_name(&self) -> bool {
        let elsewhere = self.settings_open
            || self.mods_open
            || self.shots.open
            || self.account.open
            || self.at_home();
        self.signing_up && self.asks_name() && self.name.is_empty() && !elsewhere
    }

    /// Whether a game runs, at any server.
    fn plays_any(&self) -> bool {
        !self.games.is_empty() || self.away.values().any(|away| !away.games.is_empty())
    }

    /// The next build to download ahead, once the game is whole.
    fn next_build(&self) -> Option<ahead::Job> {
        let info = self.info.as_ref().filter(|_| matches!(self.files, Files::Ready))?;
        let build = info.next_build.clone().filter(|build| *build != info.build)?;
        Some(ahead::Job { base: info.files.clone()?, folder: self.folder(), build })
    }

    /// Downloads the next build while no game runs and nothing else is under way.
    fn go_ahead(&mut self) -> Task<Message> {
        let quiet = !self.plays_any() && !self.signing_in && !self.updating;
        let job = self.next_build().filter(|_| quiet && self.settings.ahead);
        let Some(job) = job else {
            if self.ahead.state == ahead::State::Getting {
                self.ahead.stop();
            }
            return Task::none();
        };
        if !self.ahead.begin(job.clone()) {
            return Task::none();
        }
        self.say(&format!("Build {} is downloaded ahead.", job.build));
        let (agent, lock) = (self.agent.clone(), Arc::clone(&self.ahead.alone));
        let progress = Arc::clone(&self.ahead.progress);
        work(move || {
            let done = ahead::run(&agent, &job, &lock, &progress);
            Message::AheadEnded(progress, done)
        })
    }

    /// Removes what was downloaded ahead and is not wanted any more.
    fn drop_ahead(&mut self) {
        self.ahead.reset();
        let (folder, lock) = (self.folder(), Arc::clone(&self.ahead.alone));
        let (begun, before) = (Arc::clone(&self.ahead.begun), self.ahead.begun());
        std::thread::spawn(move || {
            let held = ahead::alone(&lock);
            // It may be wanted again by now.
            if held.is_some() && begun.load(Ordering::Relaxed) == before {
                ahead::clear(&folder);
            }
        });
    }

    pub fn plays(&self, name: &str) -> bool {
        self.games.iter().any(|game| game.name == name)
    }

    /// The account that the main button plays: the last one used, or the first.
    pub fn chosen(&self) -> Option<&str> {
        let names = self.accounts();
        names.iter().find(|name| **name == self.settings.name).or(names.first()).copied()
    }

    /// Starts the game for the account `name`, on a new ticket when its sign-in is kept: a ticket
    /// holds only for the address it was asked from, and for some hours.
    fn play(&mut self, name: String) -> Task<Message> {
        let ready = matches!(self.files, Files::Ready) && self.info.is_some();
        if !ready || self.signing_in || self.account.is_ending() || self.plays(&name) {
            return Task::none();
        }
        self.trouble = None;
        if let Some(token) = kept::load(self.server.as_deref().unwrap_or_default(), &name) {
            self.then_play = true;
            return self.resume(name, token);
        }
        let passing = self.passing.iter().find(|session| session.signed.name == name);
        if let Some(signed) = passing.map(|session| session.signed.clone()) {
            return self.start(&signed);
        }
        self.forget(&name);
        self.name = name;
        self.name_hidden = true;
        self.adding = true;
        let why = t!("app.type_this_accounts_password_once_more");
        self.fail(Place::SignIn, why.into()).chain(operation::focus("password"))
    }

    fn start(&mut self, signed: &SignedIn) -> Task<Message> {
        let Some(info) = &self.info else {
            return Task::none();
        };
        let rules = Arc::clone(&info.banned_mods.all);
        let bare = std::mem::take(&mut self.bare);
        let folder = if bare { apart::bare(&self.folder()) } else { self.folder_of(&signed.name) };
        let folder = match folder {
            Ok(folder) => folder,
            Err(why) => return self.fail(Place::Files, why),
        };
        if bare || rules.is_empty() {
            return self.launch(&folder, signed);
        }
        // Nothing else signs in or starts meanwhile.
        self.signing_in = true;
        self.checking_mods = true;
        self.resuming = Some(signed.name.clone());
        let signed = Box::new(signed.clone());
        work(move || {
            let checked = catch_unwind(AssertUnwindSafe(|| rules::enforce(&rules, &folder)));
            let checked =
                checked.unwrap_or_else(|_| Err(t!("app.the_mods_could_not_be_checked").into()));
            Message::ModsChecked(signed, folder, checked)
        })
    }

    fn mods_checked(
        &mut self,
        signed: &SignedIn,
        folder: &std::path::Path,
        checked: Result<(Vec<Broken>, Option<String>), String>,
    ) -> Task<Message> {
        self.signing_in = false;
        self.checking_mods = false;
        self.resuming = None;
        let (broken, unread) = match checked {
            Ok(checked) => checked,
            Err(why) => return self.fail(Place::Files, why),
        };
        if let Some(why) = unread {
            self.say(&format!("Not every rule about mods was checked. {why}"));
        }
        if !broken.is_empty() {
            let server = self.info.as_ref().map_or(t!("app.the_server"), |info| &info.name);
            let why = rules::told(server, &broken);
            return self.fail(Place::Files, why);
        }
        if !matches!(self.files, Files::Ready) || self.plays(&signed.name) {
            return Task::none();
        }
        self.launch(folder, signed)
    }

    fn launch(&mut self, folder: &std::path::Path, signed: &SignedIn) -> Task<Message> {
        let Some(info) = &self.info else {
            return Task::none();
        };
        match play::start(folder, &self.own, info, signed) {
            Ok(game) => {
                self.trouble = None;
                self.crashed = None;
                self.games.push(game);
                self.remember();
                self.say("A game started.");
                if self.accounts().len() > 1 {
                    return Task::none();
                }
                window::latest().and_then(|id| window::minimize(id, true))
            }
            Err(why) => self.fail(Place::Files, why),
        }
    }

    pub fn is_together(&self, name: &str) -> bool {
        self.settings.plays_together(self.server.as_deref().unwrap_or_default(), name)
    }

    /// The picked accounts that are not in the game yet.
    pub fn together(&self) -> Vec<&str> {
        let mut names = self.accounts();
        names.retain(|name| self.is_together(name) && !self.plays(name));
        names
    }

    /// Starts the next of the accounts that start together. One that cannot stops the rest, so that
    /// what is wrong with it is seen.
    fn play_next(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        while !self.signing_in {
            if self.trouble.is_some() || self.asks_code.is_some() {
                self.queue.clear();
                self.then_arrange = false;
            }
            let Some(name) = self.queue.pop_front() else {
                if std::mem::take(&mut self.then_arrange) {
                    tasks.push(self.arrange());
                }
                break;
            };
            tasks.push(self.play(name));
        }
        Task::batch(tasks)
    }

    /// Puts the windows of the running games beside each other.
    fn arrange(&self) -> Task<Message> {
        let ids: Vec<u32> = self.games.iter().map(play::Game::id).collect();
        if ids.len() < 2 {
            return Task::none();
        }
        work(move || Message::Arranged(pc::arrange(&ids)))
    }

    /// The main button, whatever it says.
    fn main(&mut self) -> Task<Message> {
        if self.asking || self.updating || self.signing_in {
            return Task::none();
        }
        if self.info.is_none() {
            return self.ask_server();
        }
        match &self.files {
            Files::Checking => {
                self.progress.stop.store(true, Ordering::Relaxed);
                Task::none()
            }
            Files::Unknown => {
                self.trouble = None;
                self.check(false)
            }
            Files::Lacking(..) if !self.games.is_empty() => {
                self.fail(Place::Files, t!("app.close_the_game_first_then_update").into())
            }
            Files::Lacking(list, _) => {
                let list = Arc::clone(list);
                self.fetch(list)
            }
            Files::Fetching | Files::Moving => {
                self.progress.stop.store(true, Ordering::Relaxed);
                Task::none()
            }
            Files::Ready if self.asks_name() => {
                self.then_play = true;
                self.sign_in()
            }
            Files::Ready => match self.chosen().map(str::to_owned) {
                Some(name) => self.play(name),
                None => Task::none(),
            },
        }
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        let before = (self.trouble.clone(), self.mods.trouble.clone(), self.shots.trouble.clone());
        let theme = self.info.as_ref().and_then(|info| info.theme.clone());
        let task = self.act(message);
        let task = Task::batch([task, self.play_next()]);
        let task = Task::batch([task, self.go_ahead()]);
        self.discord.show(self.status());
        let named = self.info.as_ref().and_then(|info| info.theme.clone());
        if named != theme {
            self.paint();
            if let Some(unknown) = named.filter(|key| seasons::by_key(key).is_none()) {
                self.say(&format!("The server names a theme that is not known: {unknown:.40}."));
            }
        }
        let now = self.trouble.as_ref().filter(|_| self.trouble != before.0);
        let mods = self.mods.trouble.as_ref().filter(|_| self.mods.trouble != before.1);
        let shots = self.shots.trouble.as_ref().filter(|_| self.shots.trouble != before.2);
        for why in now.map(|(_, why)| why).into_iter().chain(mods).chain(shots) {
            self.log.error(why, &self.login_names());
        }
        task
    }

    /// What Discord is to show: nothing unless the player wants it and a game runs.
    fn status(&self) -> Option<discord::Status> {
        let here = std::iter::once((&self.info, &self.games));
        let away = self.away.values().map(|away| (&away.info, &away.games));
        let mut playing = here.chain(away).filter(|(_, games)| !games.is_empty());
        playing.find_map(|(info, _)| {
            let info = info.as_ref().filter(|_| self.settings.discord)?;
            let app = info.discord_app.clone()?;
            Some(discord::Status { app, server: info.name.clone() })
        })
    }

    /// Writes down every game that runs.
    fn remember(&self) {
        let here = self.server.as_deref().unwrap_or_default();
        let away = self
            .away
            .iter()
            .flat_map(|(server, away)| away.games.iter().map(move |game| (server.as_str(), game)));
        play::remember(&self.own, self.games.iter().map(|game| (here, game)).chain(away));
    }

    /// Whether another server can be opened: nothing is under way at this one but its games.
    pub fn may_switch(&self) -> bool {
        !self.busy()
            && !self.asking
            && !self.updating
            && !self.signing_in
            && !self.parting
            && self.queue.is_empty()
            && !self.mods.busy()
            && !self.account.is_ending()
            && !self.assign.as_ref().is_some_and(|asked| asked.working)
    }

    /// Leaves the server that is open, its games running, and goes to `server`; none asks for an
    /// address.
    fn go_to(&mut self, server: Option<String>) -> Task<Message> {
        self.account.leave(&self.agent, self.info.as_ref());
        self.account.hide();
        let left = Away {
            info: self.info.take(),
            games: std::mem::take(&mut self.games),
            passing: std::mem::take(&mut self.passing),
        };
        if let Some(address) = self.server.take()
            && !(left.games.is_empty() && left.passing.is_empty())
        {
            self.away.insert(address, left);
        }
        if let Some(back) = server.as_ref().and_then(|server| self.away.remove(server)) {
            (self.games, self.passing) = (back.games, back.passing);
        }
        self.end_code();
        self.name.clear();
        self.banners.clear();
        self.revealed.clear();
        self.mods.leave();
        self.home = home::Home::default();
        (self.mods_open, self.shots.open, self.adding) = (false, false, false);
        self.signing_up = false;
        (self.newer, self.trouble, self.crashed) = (None, None, None);
        (self.mods_of, self.assign) = (None, None);
        (self.then_play, self.then_arrange, self.bare) = (false, false, false);
        self.files = Files::Unknown;
        self.close_settings();
        self.server = server;
        self.ask_server()
    }

    fn open_server(&mut self, address: &str) -> Task<Message> {
        self.adding_server = false;
        self.settings.open_server(address);
        self.save();
        self.go_to(Some(address.to_owned()))
    }

    /// Every login name that the launcher knows, to keep them out of the log.
    fn login_names(&self) -> Vec<&str> {
        let kept = self.settings.accounts.iter().chain(&self.settings.own_mods);
        let mut names: Vec<&str> = kept.map(|account| account.name.as_str()).collect();
        names.extend(self.accounts());
        names.extend([self.settings.name.as_str(), self.name.trim()]);
        names
    }

    fn say(&self, words: &str) {
        self.log.say(words, &self.login_names());
    }

    /// What a help request needs to know, without login names.
    fn details(&self) -> String {
        let mut text = self.about();
        let errors = self.log.errors();
        text.push_str(if errors.is_empty() { "No errors.\n" } else { "Last errors:\n" });
        for error in errors {
            text.push_str(&error);
            text.push('\n');
        }
        log::clean(&text, &self.login_names())
    }

    /// The launcher, the game and this PC, as a help request has them.
    fn about(&self) -> String {
        let game = self.folder();
        let list = std::fs::read_dir(game.join("mods")).into_iter().flatten().flatten();
        let mods: Vec<PathBuf> =
            list.map(|entry| entry.path()).filter(|file| assign::name(file).is_some()).collect();
        let off = mods.iter().filter(|file| file.extension().is_some_and(|end| end == "disabled"));
        let off = off.count();
        let own = self.accounts().into_iter().filter(|name| self.has_own_mods(name)).count();
        let state = match &self.files {
            Files::Unknown => "not checked",
            Files::Checking => "being checked",
            Files::Lacking(_, lacks) if lacks.all => "not installed",
            Files::Lacking(..) => "needs an update",
            Files::Fetching => "downloading",
            Files::Moving => "being moved",
            Files::Ready => "ready",
        };
        let windows = sysinfo::System::long_os_version().unwrap_or_else(|_| "unknown".into());
        let kernel = sysinfo::System::kernel_version().unwrap_or_default();
        let build = self.info.as_ref().map_or("unknown", |info| info.build.as_str());
        format!(
            "LibreTRV Launcher {VERSION}\nWindows: {windows} ({kernel})\nLanguage: {}\nGame build: {build}, {state}\n\
             Folder: {}\nMods: {} on, {off} off, {own} accounts with mods of their own\n",
            texts::language().name(),
            game.display(),
            mods.len() - off,
        )
    }

    fn report_bug(&mut self, message: bug::Message) -> Task<Message> {
        use bug::Message::{Close, Look, Open, Send, Stand, Went, WithDetails, Write};
        match message {
            Open => {
                let (Some(info), Some(server)) = (self.info.clone(), &self.server) else {
                    return Task::none();
                };
                let mut names = self.login_names();
                names.extend(self.settings.accounts.iter().filter_map(|one| one.shown.as_deref()));
                let log = self.log.last(bug::DETAILS_MAX);
                let details = bug::details(&self.about(), &log, &names);
                self.bug.show(&details, self.settings.bugs(server));
                self.close_settings();
                let keys = self.bug.keys();
                if keys.is_empty() || cfg!(test) {
                    return bug::focus();
                }
                let agent = self.agent.clone();
                let asked = work(move || {
                    let told = bug::ask(&agent, &info, &keys);
                    Message::Bug(Stand(keys, told))
                });
                return Task::batch([bug::focus(), asked]);
            }
            Close => self.bug.open = false,
            Write(action) => self.bug.write(action),
            Look(action) => self.bug.look(action),
            WithDetails(with) => self.bug.set_with_details(with),
            Send => {
                let (Some(info), Some(server)) = (self.info.clone(), self.server.clone()) else {
                    return Task::none();
                };
                let Some(report) = self.bug.report() else { return Task::none() };
                self.bug.begin();
                if cfg!(test) {
                    return Task::none();
                }
                let agent = self.agent.clone();
                return work(move || {
                    let key = bug::send(&agent, &info, &report);
                    Message::Bug(Went(server, report.title(), key))
                });
            }
            Went(server, said, Ok(key)) => {
                let at = chrono::Local::now().format("%Y-%m-%d").to_string();
                let sent = settings::Sent { server, key, at, said };
                let here = self.server.as_ref() == Some(&sent.server);
                self.settings.add_bug(sent.clone(), bug::KEPT);
                self.save();
                self.bug.done(here.then_some(sent));
                self.say("A bug report was sent.");
            }
            Went(_, _, Err(why)) => self.bug.failed(why),
            Stand(keys, told) => {
                let gone = self.bug.stand(&keys, told);
                if !gone.is_empty() {
                    self.settings.bugs.retain(|sent| !gone.contains(&sent.key));
                    self.save();
                }
            }
        }
        Task::none()
    }

    fn act(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::ServerTyped(typed) => self.typed_server = typed,
            Message::Connect => match server::address(&self.typed_server) {
                Ok(address) => {
                    let known = self.settings.servers();
                    if let Some(known) = known.iter().find(|one| one.eq_ignore_ascii_case(&address))
                    {
                        return self.open_server(known);
                    }
                    self.server = Some(address);
                    return self.ask_server();
                }
                Err(why) => return self.fail(Place::Server, why),
            },
            Message::LeaveServer => return self.leave_server(),
            Message::OpenServer(address) => {
                if self.may_switch() && self.server.as_ref() != Some(&address) {
                    return self.open_server(&address);
                }
            }
            Message::AddServer(true) => {
                if self.may_switch() {
                    self.adding_server = true;
                    self.typed_server.clear();
                    return self.go_to(None);
                }
            }
            Message::AddServer(false) => {
                if self.may_switch() {
                    self.adding_server = false;
                    return self.go_to(self.settings.server());
                }
            }
            Message::NameTyped(typed) => {
                self.name_hidden &= !typed.is_empty();
                self.name = typed;
            }
            Message::RevealTyped => self.name_hidden = !self.name_hidden,
            Message::Reveal(name) => {
                if !self.revealed.remove(&name) {
                    self.revealed.insert(name);
                }
            }
            Message::Shown(server, name, shown) => {
                if shown.is_some() {
                    self.settings.set_shown(&server, &name, shown);
                    self.save();
                }
            }
            Message::PasswordTyped(typed) => {
                self.password.zeroize();
                self.password = typed;
            }
            Message::CodeTyped(typed) => self.code = typed,
            Message::MailAgain => return self.mail_again(),
            Message::SignIn => return self.sign_in(),
            Message::Discord(on) => {
                self.settings.discord = on;
                self.save();
            }
            Message::Ahead(on) => {
                self.settings.ahead = on;
                self.save();
                if !on {
                    self.drop_ahead();
                }
            }
            Message::AheadEnded(progress, done) => match self.ahead.ended(&progress, done) {
                Some(why) => self.say(&format!("The next build is not downloaded ahead. {why}")),
                None if self.ahead.state == ahead::State::Done => {
                    self.say("The next build is there.");
                }
                None => {}
            },
            Message::Keep(keep) => {
                self.settings.keep = keep;
                self.save();
            }
            Message::Play(name) => {
                self.bare = false;
                return self.play(name);
            }
            Message::PlayBare(name) => {
                self.bare = true;
                return self.play(name);
            }
            Message::SignOut(name) => self.sign_out(&name),
            Message::ShowAccounts => {
                self.signing_up = false;
                self.trouble = None;
                self.adding = false;
                self.end_code();
            }
            Message::Called => {
                let front = window::latest().and_then(|id| {
                    Task::batch([window::minimize(id, false), window::gain_focus(id)])
                });
                return Task::batch([front, self.take_link()]);
            }
            Message::AddAccount => {
                self.trouble = None;
                self.adding = true;
                self.name.clear();
                self.name_hidden = false;
                self.end_code();
                return operation::focus("name");
            }
            Message::SignUp(page) => {
                self.signing_up = true;
                open(&page);
                return operation::focus("name");
            }
            Message::Main => return self.main(),
            Message::Together(name, on) => {
                let server = self.server.clone().unwrap_or_default();
                self.settings.set_together(&server, &name, on);
                self.save();
            }
            Message::PlayTogether => {
                self.trouble = None;
                self.queue = self.together().into_iter().map(str::to_owned).collect();
                self.then_arrange = true;
            }
            Message::Arrange => return self.arrange(),
            Message::Arranged(done) => {
                if let Err(why) = done {
                    let why = t!("app.the_windows_could_not_be_arranged", why);
                    return self.fail(Place::SignIn, why);
                }
            }
            Message::Home(home::Message::Show) => {
                (self.mods_open, self.shots.open, self.home.open) = (false, false, true);
                self.account.hide();
                return self.look_around(false);
            }
            Message::Home(home::Message::Again) => return self.look_around(true),
            Message::Home(home::Message::Said(api, said)) => {
                if let Some(why) = &said.trouble {
                    self.say(why);
                }
                self.home.said(&api, said);
            }
            Message::ShowShots => {
                (self.mods_open, self.home.open) = (false, false);
                self.account.hide();
                return self.shots.show();
            }
            Message::Account(message) => return self.account_page(message),
            Message::Shots(message) => return self.shots.update(message),
            Message::ShowMods(show) => {
                self.mods_open = show;
                (self.shots.open, self.home.open) = (false, false);
                self.account.hide();
                if show {
                    return self.open_mods();
                }
            }
            Message::PickFiles => {
                return work(|| {
                    let picker = rfd::FileDialog::new()
                        .add_filter(t!("app.trove_mods"), &["tmod", "zip", "tpack"]);
                    Message::Files(picker.pick_files().unwrap_or_default())
                });
            }
            Message::Files(files) => self.add_files(files),
            Message::AssignMod(path) => self.assign_mod(path),
            Message::AssignTo(place) => {
                if let Some(asked) = &mut self.assign
                    && !asked.picked.remove(&place)
                {
                    asked.picked.insert(place);
                }
            }
            Message::Assign => return self.assign(),
            Message::AssignEnd => {
                self.assign = None;
                self.mods.trouble = None;
            }
            Message::Assigned(parted, done) => {
                let server = self.server.clone().unwrap_or_default();
                for name in &parted {
                    self.settings.set_own_mods(&server, name, true);
                }
                if !parted.is_empty() {
                    self.save();
                }
                self.assign = None;
                let read = self.open_mods();
                self.mods.trouble = done.err();
                return read;
            }
            Message::ModsOf(name) => {
                self.mods_of = name;
                return self.open_mods();
            }
            Message::OwnMods(name, true) => {
                self.parting = true;
                self.mods.trouble = None;
                let game = self.folder();
                return work(move || {
                    let done = apart::prepare(&game, &name).map(|_| ());
                    Message::Parted(name, done)
                });
            }
            Message::OwnMods(name, false) => {
                let server = self.server.clone().unwrap_or_default();
                self.settings.set_own_mods(&server, &name, false);
                self.save();
            }
            Message::Parted(name, done) => {
                self.parting = false;
                match done {
                    Ok(()) => {
                        let server = self.server.clone().unwrap_or_default();
                        self.settings.set_own_mods(&server, &name, true);
                        self.save();
                        return self.open_mods();
                    }
                    Err(why) => self.mods.trouble = Some(why),
                }
            }
            Message::Mods(message) => return self.mods.update(message),
            Message::OpenSettings => {
                self.settings_open = true;
                return keys::let_go();
            }
            Message::Link(message) => return self.answer_link(message),
            Message::Bug(message) => return self.report_bug(message),
            Message::CloseSettings => self.close_settings(),
            Message::CopyDetails => {
                self.copied = true;
                return iced::clipboard::write(self.details());
            }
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
                self.crashed = None;
                return self.check(true);
            }
            Message::Open(url) => open(&url),
            Message::Tick => return self.tick(),
            Message::Key(event) => return self.key(&event),
            Message::Shade(shade) => {
                self.settings.shade = shade;
                self.save();
                self.paint();
            }
            Message::Unfocused => self.unfocused = true,
            Message::Theme(pick) => {
                self.settings.theme = pick;
                self.save();
                self.paint();
            }
            Message::Text(text) => {
                self.settings.text = text;
                self.save();
                return Task::done(Message::Fit);
            }
            Message::Language(picked) => {
                self.settings.language = picked;
                self.save();
                texts::pick(picked);
            }
            Message::Fit => {
                let (text, least) = (self.settings.text, least_size(self.settings.text));
                let least = Size::new(least.width / text.factor(), least.height / text.factor());
                return window::latest().and_then(move |id| window::set_min_size(id, Some(least)));
            }
            // A minimized window is far off every screen and has no size.
            Message::Placed(at) => {
                let factor = self.settings.text.factor();
                if at.x * factor > -20_000.0 && at.y * factor > -20_000.0 {
                    self.place().at = Some((at.x * factor, at.y * factor));
                }
            }
            Message::Sized(size) => {
                let factor = self.settings.text.factor();
                if size.width >= 100.0 && size.height >= 100.0 {
                    self.place().size = (size.width * factor, size.height * factor);
                }
            }
            Message::Screens(screens) => {
                let screens = screens.unwrap_or_else(|why| {
                    self.say(&format!("The screens are not known: {why}"));
                    Vec::new()
                });
                let place = self.settings.place.unwrap_or(FIRST_PLACE);
                let (Some((x, y)), false) = (place.at, screens.is_empty()) else {
                    return Task::none();
                };
                let size = Size::new(place.size.0, place.size.1);
                if let Some(at) = pc::back_on_screen(Point::new(x, y), size, &screens) {
                    return window::latest().and_then(move |id| window::move_to(id, at));
                }
            }
            // Recovery codes are shown this once.
            Message::Close(_) if !self.account.codes.is_empty() && !self.account.open => {
                return self.account_page(account::Message::Show);
            }
            Message::Close(id) => return window::is_maximized(id).map(Message::Closing),
            Message::Closing(maximized) => {
                self.close(maximized);
                return iced::exit();
            }
            Message::Server(answer) => return self.server_answered(answer),
            Message::Watch => {
                // Not every launcher at the same moment.
                self.see_windows();
                let spread = Duration::from_millis(u64::from(std::process::id()) * 7919 % 180_000);
                let news = self.look(Duration::from_secs(9 * 60) + spread);
                return Task::batch([news, self.look_around(false)]);
            }
            Message::Focused => {
                self.unfocused = false;
                self.see_windows();
                let news = Task::batch([self.look(STALE), self.look_around(false)]);
                return if self.awaits_name() {
                    Task::batch([operation::focus("name"), news])
                } else {
                    news
                };
            }
            Message::Looked(server, answer, newer) => return self.looked(&server, answer, newer),
            Message::UpdateLauncher => return self.update_launcher(),
            Message::LauncherUpdated(done) => {
                self.updating = false;
                self.newer = None;
                if self.go_on_in(done) {
                    return iced::exit();
                }
            }
            Message::Updated(info, done) => return self.updated(*info, done),
            Message::Banners(server, pictures) => {
                if self.server.as_ref() == Some(&server) {
                    self.banners = pictures.into();
                }
            }
            Message::NextBanner => self.banners.rotate_left(1.min(self.banners.len())),
            Message::Checked(Ok((list, _)))
                if self.info.as_ref().is_some_and(|info| info.build != list.build) =>
            {
                return self.check(false);
            }
            Message::Checked(Ok((_, lacks))) if lacks.files == 0 => {
                if lacks.removed > 0 {
                    self.say(&format!("{} files of an earlier build removed.", lacks.removed));
                }
                self.files = Files::Ready;
                if self.next_build().is_none() {
                    self.drop_ahead();
                }
            }
            Message::Checked(Ok((list, lacks))) => {
                self.say(&format!("{} files to download.", lacks.files));
                self.files = Files::Lacking(list, lacks);
            }
            Message::Checked(Err(why)) => {
                self.files = Files::Unknown;
                if why == files::STOPPED {
                    return Task::none();
                }
                return self.fail(Place::Files, why);
            }
            Message::Fetched(Ok(())) => {
                let whole = files::lock(&self.progress.whole).take();
                if let Some(why) = whole {
                    self.say(&format!("Not every compressed copy could be used. {why}"));
                }
                self.say("The download is done.");
                return self.check(false);
            }
            Message::Fetched(Err(why)) => {
                let check = self.check(false);
                if why != files::STOPPED {
                    self.trouble = Some((Place::Files, why));
                }
                return check;
            }
            Message::SignedIn(answer) => return self.sign_in_answered(answer),
            Message::ModsChecked(signed, folder, checked) => {
                return self.mods_checked(&signed, &folder, checked);
            }
            Message::Folder(None) => {}
            Message::Folder(Some(folder)) => {
                // A server that hands out no files plays from a game that is there.
                let hands_out = self.info.as_ref().is_some_and(|info| info.files.is_some());
                if let Err(why) = settings::may_hold_game(&folder)
                    && hands_out
                {
                    return self.fail(Place::Files, why);
                }
                if self.settings.is_taken(&self.own, &folder) {
                    let why = t!("app.another_servers_game_is_there_choose");
                    return self.fail(Place::Files, why.into());
                }
                let from = self.folder();
                if moving::has_game(&from) && !moving::has_game(&folder) {
                    let why = moving::may_move(&from, &folder).err();
                    self.moving = Some(Move { to: folder, why });
                    return Task::none();
                }
                return self.take_folder(folder);
            }
            Message::MoveEnd => self.moving = None,
            Message::MoveTo(along) => {
                let free = self.games.is_empty() && !self.busy();
                let Some(asked) = self.moving.take_if(|_| free) else {
                    return Task::none();
                };
                if !along {
                    return self.take_folder(asked.to);
                }
                return self.move_game(asked.to);
            }
            Message::Moved(from, to, done) => return self.moved(from, to, done),
            Message::OldGone(done) => {
                if let Err(why) = done {
                    return self.fail(Place::Files, why);
                }
            }
        }
        Task::none()
    }

    fn take_folder(&mut self, folder: PathBuf) -> Task<Message> {
        self.settings.set_folder(folder);
        self.trouble = None;
        self.save();
        self.check(false)
    }

    fn move_game(&mut self, to: PathBuf) -> Task<Message> {
        self.close_settings();
        self.trouble = None;
        self.progress = Arc::default();
        self.files = Files::Moving;
        self.ahead.reset();
        let (from, progress) = (self.folder(), Arc::clone(&self.progress));
        let lock = Arc::clone(&self.ahead.alone);
        work(move || {
            let _held = ahead::alone(&lock);
            let done = moving::run(&from, &to, &progress);
            Message::Moved(from, to, done)
        })
    }

    fn moved(&mut self, from: PathBuf, to: PathBuf, done: Result<bool, String>) -> Task<Message> {
        self.files = Files::Unknown;
        let old_there = match done {
            Ok(old_there) => old_there,
            Err(why) => {
                let check = self.check(false);
                if why != files::STOPPED {
                    self.trouble = Some((Place::Files, why));
                }
                return check;
            }
        };
        self.say("The game moved to another folder.");
        if let Err(why) = mods::moved(&from, &to) {
            self.mods.trouble = Some(why);
        }
        self.settings.set_folder(to.clone());
        // The old game goes only once the new place is written down.
        let old = match self.settings.save(&self.own) {
            Ok(()) if old_there => work(move || Message::OldGone(moving::remove_old(&from, &to))),
            Ok(()) => Task::none(),
            Err(why) => self.fail(Place::Files, why),
        };
        Task::batch([old, self.check(false)])
    }

    /// Writes down the window's place. A maximized one goes back to the size it had before.
    fn close(&mut self, maximized: bool) {
        let place = if maximized { self.settings.place } else { self.placed };
        let place = place.unwrap_or(FIRST_PLACE);
        self.settings.place = Some(settings::Place { maximized, ..place });
        if let Err(why) = self.settings.save(&self.own) {
            self.log.error(&why, &[]);
        }
    }

    /// Asks about a link that a web page opened. One at a time: another that comes while the
    /// window asks could take the place of the first just as the player presses Yes.
    fn take_link(&mut self) -> Task<Message> {
        let Some(link) = link::take(&self.own) else { return Task::none() };
        if self.link.is_some() {
            return Task::none();
        }
        self.close_settings();
        self.link = Some(match link {
            Err(()) => link::Page::Bad,
            Ok(_) if !self.folder().join(play::EXE).is_file() => link::Page::NoGame,
            Ok(link) => link::Page::Asks(link),
        });
        keys::let_go()
    }

    fn answer_link(&mut self, message: link::Message) -> Task<Message> {
        use link::{Link, Page};
        match (message, self.link.take()) {
            (link::Message::Yes, Some(Page::Asks(Link::Pack(id)))) => {
                self.link = Some(Page::Looking(id.clone()));
                if cfg!(test) {
                    return Task::none();
                }
                work(move || {
                    let found = mods::variants(&id);
                    Message::Link(link::Message::Found(id, found))
                })
            }
            (link::Message::Yes, Some(Page::Asks(Link::Mods(code, _)))) => {
                let read = self.show_shared_mods();
                let steps =
                    [share::Message::Open, share::Message::Typed(code), share::Message::Look];
                let steps = steps.map(|step| share::update(&mut self.mods, step));
                Task::batch([read, Task::batch(steps)])
            }
            (link::Message::Found(id, found), Some(Page::Looking(asked))) if id == asked => {
                self.link = Some(match found {
                    Ok(found) if found.is_empty() => {
                        Page::Failed(t!("link.the_pack_is_gone").into())
                    }
                    Ok(found) => Page::Pack(id, found),
                    Err(why) => Page::Failed(why),
                });
                Task::none()
            }
            (link::Message::Get(variant), Some(Page::Pack(id, _)))
                if self.mods.doing.is_empty() =>
            {
                let read = self.show_shared_mods();
                self.mods.share = None;
                Task::batch([read, self.mods.update(mods::Message::GetPack(id, Some(variant)))])
            }
            (link::Message::No, _) => Task::none(),
            (_, page) => {
                self.link = page;
                Task::none()
            }
        }
    }

    /// Opens the Mods tab at the mods that every account plays with but those with their own.
    fn show_shared_mods(&mut self) -> Task<Message> {
        (self.shots.open, self.home.open) = (false, false);
        self.account.hide();
        self.mods_open = true;
        (self.mods_of, self.assign) = (None, None);
        self.mods.page = mods::Page::Mine;
        self.open_mods()
    }

    fn close_settings(&mut self) {
        self.moving = None;
        self.settings_open = false;
        self.copied = false;
    }

    fn mail_again(&mut self) -> Task<Message> {
        let Some(info) = self.info.clone().filter(|_| !self.signing_in) else {
            return Task::none();
        };
        self.code.zeroize();
        self.send_sign_in(info)
    }

    fn server_answered(&mut self, answer: Result<Box<ServerInfo>, String>) -> Task<Message> {
        self.asking = false;
        let info = match answer {
            Ok(info) => *info,
            Err(why) => {
                self.trouble = Some((Place::Server, why));
                if self.settings.server().is_some() && !self.adding_server {
                    return Task::none();
                }
                self.server = None;
                return operation::focus("server");
            }
        };
        if self.settings.servers().is_empty() {
            self.settings.server.clone_from(&self.server);
        }
        if let Some(server) = self.server.clone() {
            self.adding_server = false;
            self.settings.open_server(&server);
            self.settings.names.insert(server, look::short(&info.name, 40));
            self.save();
        }
        let Some(base) = info.files.clone() else {
            return self.enter(info);
        };
        // A new launcher would not know the sign-ins that are not kept, so its button waits for a press.
        if update::just_updated() || !self.away.is_empty() || !self.passing.is_empty() {
            return self.enter(info);
        }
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
        if self.go_on_in(done) {
            return iced::exit();
        }
        self.enter(info)
    }

    /// Starts the launcher that an update put in place; false when this one stays.
    /// Starts the launcher that takes this one's place, which asks what this one still asks.
    fn start_newer(&self, exe: &std::path::Path) -> std::io::Result<()> {
        if let Some(link::Page::Asks(link)) = &self.link {
            link::hand_over(&self.own, &link.written())?;
        }
        update::start(exe)
    }

    fn go_on_in(&mut self, done: Result<Option<PathBuf>, String>) -> bool {
        match done {
            Ok(Some(exe)) => match self.start_newer(&exe) {
                Ok(()) => return true,
                Err(error) => {
                    let why = t!("app.the_updated_launcher_did_not_start", error);
                    self.trouble = Some((Place::Server, why));
                }
            },
            Ok(None) => {}
            Err(why) => self.trouble = Some((Place::Server, why)),
        }
        false
    }

    fn enter(&mut self, info: ServerInfo) -> Task<Message> {
        let banner = self.fetch_banner(&info);
        self.say(&format!("{} plays build {}.", info.name, info.build));
        if info.banned_mods.ignored > 0 {
            let count = info.banned_mods.ignored;
            self.say(&format!("{count} of the server's rules about mods cannot be read."));
        }
        self.info = Some(info);
        let (server, name) = (self.server.clone().unwrap_or_default(), self.settings.name.clone());
        if kept::adopt(&server, &name) {
            self.settings.add_account(&server, &name);
            self.save();
        }
        let first = if self.name.is_empty() { "name" } else { "password" };
        Task::batch([banner, self.check(false), self.ask_shown(), operation::focus(first)])
    }

    /// Forgets the typed or added server and its sign-ins, and goes to another.
    fn leave_server(&mut self) -> Task<Message> {
        let accounts: Vec<String> = self.accounts().into_iter().map(str::to_owned).collect();
        for name in accounts {
            self.sign_out(&name);
        }
        if self.settings.current.is_none() {
            self.settings.server = None;
        } else if let Some(server) = &self.server {
            self.settings.drop_server(server);
        }
        let next = self.settings.servers().into_iter().next();
        if let Some(next) = &next {
            self.settings.open_server(next);
        }
        self.save();
        self.go_to(next)
    }

    /// Whether the player chose the server that is open, rather than whoever gave them the launcher.
    pub fn may_leave(&self) -> bool {
        self.settings.current.is_some() || self.settings.server == self.server
    }

    fn sign_in_answered(&mut self, answer: Result<Box<SignedIn>, Refused>) -> Task<Message> {
        self.signing_in = false;
        let resuming = self.resuming.take();
        let play = std::mem::take(&mut self.then_play);
        let signed = match answer {
            Ok(signed) => *signed,
            Err(refused) => {
                let ended = matches!(refused, Refused::Ended(_));
                let why = match refused {
                    Refused::Failed(why) => why,
                    Refused::Code { mailed, wrong, why } => {
                        self.asks_code = Some(mailed);
                        self.then_play = play;
                        if wrong {
                            self.trouble = Some((Place::SignIn, why));
                        } else {
                            self.code_ask = why;
                        }
                        return operation::focus("code");
                    }
                    Refused::Told(why) | Refused::Ended(why) => {
                        self.asks_code = None;
                        if let Some(name) = resuming {
                            if ended {
                                self.forget(&name);
                            }
                            self.name = name;
                            self.name_hidden = true;
                            self.adding = true;
                        }
                        why
                    }
                };
                return self.fail(Place::SignIn, why).chain(operation::focus("password"));
            }
        };
        (self.adding, self.signing_up) = (false, false);
        self.end_code();
        self.trouble = None;
        self.name.clear();
        self.settings.name = signed.name.clone();
        self.save();
        if let Some(token) = &signed.token {
            let server = self.server.clone().unwrap_or_default();
            match kept::save(&server, &signed.name, token) {
                Ok(()) => {
                    self.settings.add_account(&server, &signed.name);
                    self.settings.set_shown(&server, &signed.name, signed.shown.clone());
                    self.save();
                }
                Err(why) => self.trouble = Some((Place::Files, why)),
            }
        } else {
            self.passing.retain(|session| session.signed.name != signed.name);
            self.passing.push(Session { signed: signed.clone(), since: Instant::now() });
        }
        if play && matches!(self.files, Files::Ready) && !self.plays(&signed.name) {
            return self.start(&signed);
        }
        Task::none()
    }

    fn tick(&mut self) -> Task<Message> {
        self.measure();
        let mut gone = 0;
        for away in self.away.values_mut() {
            gone += away.games.extract_if(.., |game| !game.runs()).count();
        }
        if gone > 0 {
            self.remember();
            self.say("A game at another server ended.");
        }
        let ended: Vec<Game> = self.games.extract_if(.., |game| !game.runs()).collect();
        if ended.is_empty() {
            return Task::none();
        }
        self.remember();
        self.say("A game ended.");
        let soon = ended.iter().find(|game| game.age() < TOO_SOON);
        let crashed = ended.iter().find(|game| game.crashed).or(soon);
        if let Some(game) = crashed {
            let why = if game.crashed {
                t!("app.the_game_of_crashed", name = self.label(&game.name))
            } else {
                t!("app.the_game_of_closed_right_after", name = self.label(&game.name))
            };
            self.crashed = Some(game.name.clone());
            self.trouble = Some((Place::Files, why));
        }
        if crashed.is_none() && !self.games.is_empty() {
            return Task::none();
        }
        window::latest().and_then(|id| window::minimize(id, false))
    }

    /// Keys that nothing took: Tab goes to the next thing to press or fill in, Escape closes the settings, Enter
    /// presses the main button.
    fn key(&mut self, event: &keyboard::Event) -> Task<Message> {
        let keyboard::Event::KeyPressed { key: Key::Named(key), modifiers, .. } = event else {
            return Task::none();
        };
        match key {
            Named::Tab => {
                let over = self.settings_open || self.link.is_some() || self.bug.open;
                return keys::step(modifiers.shift(), over);
            }
            Named::ArrowDown | Named::ArrowUp | Named::PageDown | Named::PageUp
                if self.at_home() && self.link.is_none() && !self.bug.open =>
            {
                let by = match key {
                    Named::ArrowDown => 60.0,
                    Named::ArrowUp => -60.0,
                    Named::PageDown => 300.0,
                    _ => -300.0,
                };
                return operation::scroll_by(home::LIST, AbsoluteOffset { x: 0.0, y: by });
            }
            Named::Escape if self.link.is_some() => self.link = None,
            // Whatever the window asks over the rest, Enter is no answer to it and starts no game.
            Named::Enter if self.link.is_some() || self.bug.open => {}
            Named::Escape if self.bug.open => self.bug.open = false,
            Named::Escape if self.account.open && !self.settings_open => {
                return self.account_page(account::Message::Fold);
            }
            Named::Escape if !self.settings_open && self.mods_open && self.mods.share.is_some() => {
                return share::update(&mut self.mods, share::Message::Close);
            }
            Named::Escape => self.close_settings(),
            Named::Enter
                if !self.settings_open
                    && !self.mods_open
                    && !self.shots.open
                    && !self.account.open
                    && !self.at_home()
                    && !matches!(self.files, Files::Fetching | Files::Moving) =>
            {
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
        self.ahead.stop();
        self.password.zeroize();
    }
}

/// Runs `job` on a thread of its own and brings its message back.
pub fn work(job: impl FnOnce() -> Message + Send + 'static) -> Task<Message> {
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
    if server::secure(url).is_ok() && !cfg!(test) {
        let _ = std::process::Command::new("explorer.exe").arg(url).spawn();
    }
}

#[cfg(test)]
pub mod tests {
    use iced_test::Simulator;

    use super::*;

    /// A launcher that knows its server and has the game in `own`.
    pub fn ready(own: &std::path::Path) -> Launcher {
        std::fs::create_dir_all(own.join("Game")).unwrap();
        std::fs::write(own.join("Game").join(play::EXE), "").unwrap();
        let info = r#"{"name": "Example", "login": "https://example.org",
            "game": "example.org:1", "build": "X", "sign_up": "https://example.org/join"}"#;
        let mut launcher = Launcher::new(own.to_owned());
        launcher.settings.shade = Shade::Dark;
        launcher.settings.theme = Pick::Never;
        launcher.paint();
        launcher.server = Some(format!("https://test-app-{}.invalid", std::process::id()));
        launcher.info = Some(serde_json::from_str(info).unwrap());
        launcher.files = Files::Ready;
        launcher
    }

    /// Presses what shows `words`, and with the folder in `TRV_PICTURES` draws the window there
    /// as `picture` first.
    pub fn press(launcher: &mut Launcher, words: &str, picture: &str) -> usize {
        let window: Simulator<Message> = Simulator::with_size(
            iced::Settings { default_font: look::FONT, ..iced::Settings::default() },
            Size::new(1000.0, if launcher.settings_open { 800.0 } else { 640.0 }),
            view::view(launcher),
        );
        let mut window = window;
        if let Some(folder) = std::env::var_os("TRV_PICTURES") {
            let drawn = window.snapshot(&launcher.theme).unwrap();
            assert!(drawn.matches_image(PathBuf::from(folder).join(picture)).unwrap());
        }
        if words.is_empty() {
            return 0;
        }
        window.click(words).unwrap_or_else(|error| panic!("{words}: {error:?}"));
        let messages: Vec<Message> = window.into_messages().collect();
        let count = messages.len();
        for message in messages {
            let _ = launcher.update(message);
        }
        count
    }

    /// Draws the window in each look, scrolled to what has the id `at`.
    fn look_at(launcher: &mut Launcher, name: &str, at: &str) {
        keys::tests::each_look(|shade, size, look| {
            let _ = launcher.update(Message::Shade(shade));
            let theme = launcher.theme.clone();
            let mut window = keys::tests::Window::new(view::view(launcher), size);
            window.show(at);
            window.save(&theme, &format!("{name}-{look}"));
        });
    }

    #[test]
    fn it_speaks_the_language_picked() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        launcher.settings_open = true;
        press(&mut launcher, "Deutsch", "language");
        assert_eq!(settings::language(own.path()), Some(Language::German));
        press(&mut launcher, "Schließen", "language-de");
        press(&mut launcher, "Einstellungen", "language-main");
        press(&mut launcher, "Wie Windows", "language-windows");
        assert_eq!(launcher.settings.shade, Shade::Windows, "the first of two is the colours");
        let _ = launcher.update(Message::Language(None));
        assert_eq!(
            (settings::language(own.path()), texts::language()),
            (None, Language::of_windows())
        );
    }

    #[test]
    fn the_play_tab_fits_every_window() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        launcher.info.as_mut().unwrap().discord_app = Some("1".into());
        launcher.settings.server.clone_from(&launcher.server);
        look_at(&mut launcher, "play-form", "");
        launcher.asks_code = Some(true);
        launcher.code_ask = "Type the code that we mailed to you.".into();
        look_at(&mut launcher, "play-code", "");
        launcher.end_code();
        signed_in(&mut launcher, "anna");
        signed_in(&mut launcher, "bert");
        let server = launcher.server.clone().unwrap();
        for name in ["anna", "bert"] {
            launcher.settings.set_together(&server, name, true);
        }
        launcher.newer = Some("2030.01.01a".into());
        look_at(&mut launcher, "play-accounts", "");
        launcher.crashed = Some("anna".into());
        launcher.trouble = Some((Place::Files, t!("app.the_game_of_crashed", name = "anna")));
        launcher.games = vec![Game::running("bert"), Game::running("cleo")];
        look_at(&mut launcher, "play-crashed", "");
        launcher.games.clear();
        (launcher.trouble, launcher.crashed) = (None, None);
        launcher.files = Files::Fetching;
        launcher.progress.total.store(8_100_000_000, Ordering::Relaxed);
        launcher.progress.done.store(1_400_000_000, Ordering::Relaxed);
        let now = Instant::now();
        let before = now.checked_sub(Duration::from_secs(4)).unwrap();
        launcher.pace = [(before, 1_380_000_000), (now, 1_400_000_000)].into();
        look_at(&mut launcher, "play-fetching", "");
        launcher.files = Files::Ready;
        launcher.settings_open = true;
        look_at(&mut launcher, "settings-top", "");
        look_at(&mut launcher, "settings-end", "leave");
        launcher.settings_open = false;
        launcher.settings.open_server("https://second.example.org");
        launcher.settings.open_server(&server);
        launcher.settings_open = true;
        look_at(&mut launcher, "settings-servers", "leave");
        launcher.moving = Some(Move { to: "D:/Games/Example".into(), why: None });
        look_at(&mut launcher, "settings-move", "");
        launcher.settings_open = false;
        launcher.adding_server = true;
        launcher.server = None;
        look_at(&mut launcher, "play-address", "");
        launcher.server = Some(server);
        launcher.mods_open = true;
        launcher.mods_of = Some("anna".into());
        look_at(&mut launcher, "mods-shared", "");
        let file = own.path().join("hat.tmod");
        std::fs::write(&file, "hat").unwrap();
        let _ = launcher.update(Message::Files(vec![file]));
        look_at(&mut launcher, "mods-assign", "");
        launcher.shots = shots::tests::at(own.path());
        launcher.shots.open = true;
        look_at(&mut launcher, "shots-none", "");
    }

    #[test]
    fn an_account_is_made_on_the_website() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        assert!(!launcher.awaits_name());
        press(&mut launcher, "Create an account", "sign-up-before");
        assert!(launcher.signing_up && launcher.awaits_name());
        let list = serde_json::from_str(r#"{"build": "X", "files": []}"#).unwrap();
        let lacks = Lacks { bytes: 8_100_000_000, all: true, ..Lacks::default() };
        launcher.files = Files::Lacking(Arc::new(list), lacks);
        look_at(&mut launcher, "play-sign-up", "name");
        launcher.files = Files::Ready;
        let _ = launcher.update(Message::ShowMods(true));
        assert!(!launcher.awaits_name(), "the field is not there to type in");
        let _ = launcher.update(Message::ShowMods(false));
        let _ = launcher.update(Message::NameTyped("anna".into()));
        let _ = launcher.update(Message::Focused);
        assert!(!launcher.awaits_name() && launcher.name == "anna", "what is typed stays");
        signed_in(&mut launcher, "anna");
        assert!(!launcher.signing_up);
        launcher.signing_up = true;
        let _ = launcher.go_to(None);
        assert!(!launcher.signing_up, "that was the other server's");
    }

    /// Leaves `text` as a second launcher does and lets the window see it.
    fn opens(launcher: &mut Launcher, text: &str) {
        link::hand_over(&launcher.own, text).unwrap();
        let _ = launcher.update(Message::Called);
    }

    #[test]
    fn a_link_is_asked_about_first() {
        use link::{Link, Message as Do, Page};
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        signed_in(&mut launcher, "anna");
        let _ = launcher.update(Message::OpenSettings);
        opens(&mut launcher, "libretrv:pack/amy/red-hats");
        assert!(!launcher.settings_open && launcher.log.errors().is_empty());
        look_at(&mut launcher, "link-pack", "yes");
        // Neither Enter nor another link gets past the question.
        launcher.files = Files::Ready;
        for event in iced_test::simulator::tap_key(Named::Enter, None) {
            if let iced::Event::Keyboard(event) = event {
                let _ = launcher.key(&event);
            }
        }
        opens(&mut launcher, "libretrv:pack/eve/other");
        assert!(launcher.trouble.is_none() && !launcher.signing_in && !launcher.checking_mods);
        assert!(matches!(&launcher.link, Some(Page::Asks(Link::Pack(id))) if id == "amy/red-hats"));
        assert!(launcher.mods.doing.is_empty() && !launcher.mods_open);
        let size = Size::new(1000.0, 640.0);
        assert_eq!(keys::tests::Window::new(view::view(&launcher), size).stops(true), 2);
        press(&mut launcher, "No", "link-no");
        assert!(launcher.link.is_none());
        let variant = |name: &str, titles: &[&str]| mods::Variant {
            name: name.into(),
            label: name.into(),
            mods: titles.len() as i64,
            titles: titles.iter().map(|&one| one.into()).collect(),
        };
        let found = vec![
            variant("Small", &["Red Hat", "Crystal Wings"]),
            variant("Everything", &["Red Hat", "Crystal Wings", "Better Health Bars", "Dragon"]),
        ];
        let answer = |launcher: &mut Launcher, id: &str, found: &[mods::Variant]| {
            let _ = launcher.update(Message::Link(Do::Found(id.into(), Ok(found.to_vec()))));
        };
        answer(&mut launcher, "amy/red-hats", &found);
        assert!(launcher.link.is_none(), "the player said no");

        opens(&mut launcher, "libretrv:pack/amy/red-hats");
        press(&mut launcher, "Yes, show it", "link-yes");
        assert!(matches!(&launcher.link, Some(Page::Looking(id)) if id == "amy/red-hats"));
        assert!(launcher.mods.doing.is_empty() && !launcher.mods_open);
        look_at(&mut launcher, "link-looking", "");
        answer(&mut launcher, "eve/other", &found);
        assert!(matches!(launcher.link, Some(Page::Looking(_))));
        answer(&mut launcher, "amy/red-hats", &found);
        look_at(&mut launcher, "link-found", "");
        assert!(launcher.mods.doing.is_empty(), "nothing is added yet");
        // While other mods are changed it waits, and the player's press is not lost.
        launcher.mods.doing.insert("other".into());
        let get = || Message::Link(Do::Get("Everything".into()));
        assert_eq!(press(&mut launcher, "Get it", "link-found-busy"), 0);
        let _ = launcher.update(get());
        assert!(matches!(launcher.link, Some(Page::Pack(..))));
        launcher.mods.doing.clear();
        launcher.mods_of = Some("anna".into());
        let _ = launcher.update(get());
        assert!(launcher.link.is_none() && launcher.mods_open && launcher.mods_of.is_none());
        assert!(launcher.mods.doing.contains("amy/red-hats"));
        launcher.link = Some(Page::Pack("amy/red-hats".into(), found.clone()));
        escape(&mut launcher);
        assert!(launcher.link.is_none());
        launcher.link = Some(Page::Looking("amy/red-hats".into()));
        answer(&mut launcher, "amy/red-hats", &[]);
        assert!(matches!(launcher.link, Some(Page::Failed(_))));
    }

    #[test]
    fn a_link_with_mods_shows_them_first() {
        use link::Page;
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        let ids: Vec<String> = (0..40).map(|n| format!("amy/hat-{n}")).collect();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let (code, text) = share::tests::linked(&ids);
        opens(&mut launcher, &text);
        look_at(&mut launcher, "link-mods", "");
        press(&mut launcher, "Yes, show it", "link-mods-yes");
        assert!(launcher.link.is_none() && launcher.mods_open);
        let share = launcher.mods.share.as_ref().unwrap();
        assert!(share.looks_up(&code) && launcher.mods.doing.is_empty());
        opens(&mut launcher, "libretrv:play");
        assert!(matches!(launcher.link, Some(Page::Bad)));
        look_at(&mut launcher, "link-bad", "");
        press(&mut launcher, "Close", "link-bad");
        std::fs::remove_file(own.path().join("Game").join(play::EXE)).unwrap();
        opens(&mut launcher, &text);
        assert!(matches!(launcher.link, Some(Page::NoGame)));
        look_at(&mut launcher, "link-no-game", "");
    }

    /// Waits for what a pressed button makes on its thread.
    fn wait_for(path: &std::path::Path) {
        let begun = Instant::now();
        while !path.exists() {
            assert!(begun.elapsed() < Duration::from_secs(20), "{}", path.display());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn signed_in(launcher: &mut Launcher, name: &str) {
        launcher.signing_in = true;
        let _ = launcher.update(Message::SignedIn(Ok(Box::new(play::signed(name)))));
    }

    #[test]
    fn login_names_are_hidden_until_asked_for() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        signed_in(&mut launcher, "anna");
        launcher.signing_in = true;
        let signed = SignedIn { shown: None, ..play::signed("secret") };
        let _ = launcher.update(Message::SignedIn(Ok(Box::new(signed))));
        assert_eq!(
            (launcher.label("anna"), launcher.label("secret")),
            ("anna".into(), "Account 2".into())
        );
        let sees = |launcher: &Launcher, words: &str| {
            let mut window: Simulator<Message> = Simulator::new(view::view(launcher));
            window.find(words).is_ok()
        };
        assert!(sees(&launcher, "Account 2") && !sees(&launcher, "secret"));
        let _ = launcher.update(Message::Reveal("secret".into()));
        press(&mut launcher, "", "revealed");
        assert!(sees(&launcher, "secret"));
        assert_eq!(press(&mut launcher, view::EYE_SHUT, "revealed"), 1);
        assert!(!sees(&launcher, "secret"));
        launcher.name = "secret".into();
        launcher.name_hidden = true;
        launcher.adding = true;
        press(&mut launcher, "", "name-hidden");
        assert!(!sees(&launcher, "secret"));
        press(&mut launcher, view::EYE, "name-hidden");
        assert!(!launcher.name_hidden);
    }

    #[test]
    fn each_account_has_its_own_play() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        assert!(launcher.asks_name());
        press(&mut launcher, "", "form");
        signed_in(&mut launcher, "anna");
        assert_eq!((launcher.accounts(), launcher.chosen()), (vec!["anna"], Some("anna")));
        press(&mut launcher, "Add an account", "one");
        assert!(launcher.asks_name());
        press(&mut launcher, "Back", "adding");
        assert!(!launcher.asks_name());
        press(&mut launcher, "Add an account", "one");
        signed_in(&mut launcher, "bert");
        assert_eq!((launcher.accounts(), launcher.chosen()), (vec!["anna", "bert"], Some("bert")));

        launcher.games.push(Game::running("bert"));
        assert_eq!(press(&mut launcher, "Playing", "playing"), 0);
        press(&mut launcher, "Play", "playing");
        let _ = launcher.update(Message::Play("bert".into()));
        assert!(launcher.trouble.is_none());
        let _ = launcher.update(Message::Play("anna".into()));
        assert!(launcher.trouble.is_some(), "an empty file is no game, and it was tried");

        launcher.games.clear();
        press(&mut launcher, "Sign out", "after");
        assert_eq!(launcher.accounts(), ["bert"]);
    }

    #[test]
    fn a_crash_offers_help() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        signed_in(&mut launcher, "anna");
        launcher.crashed = Some("anna".into());
        launcher.trouble = Some((Place::Files, "The game of anna crashed.".into()));
        assert_eq!(press(&mut launcher, "Start without mods", "crashed"), 1);
        let bare = own.path().join("Game/Accounts/without mods");
        assert!(bare.join("mods").is_dir() && bare.join(play::EXE).exists());
        assert!(launcher.trouble.is_some() && !launcher.bare, "an empty file is no game");
        assert_eq!(press(&mut launcher, "Check the files", "crashed-bare"), 1);
        assert!(launcher.crashed.is_none());
    }

    #[test]
    fn details_hold_no_login_name() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        let mods = own.path().join("Game/mods");
        std::fs::create_dir_all(&mods).unwrap();
        for name in ["a.tmod", "b.zip.disabled", "c.txt"] {
            std::fs::write(mods.join(name), "").unwrap();
        }
        signed_in(&mut launcher, "anna");
        launcher.settings.set_own_mods(launcher.server.as_deref().unwrap(), "anna", true);
        let _ = launcher.update(Message::Play("anna".into()));
        let _ = launcher.update(Message::Mods(mods::Message::Mine(Err("No, anna.".into()))));
        let details = launcher.details();
        assert!(!details.contains("anna"), "{details}");
        assert!(details.contains("Game build: X, ready"), "{details}");
        assert!(details.contains("Mods: 1 on, 1 off, 1 accounts"), "{details}");
        assert!(details.contains("error: The game could not be started"), "{details}");
        assert!(details.contains("error: No, (account)."), "{details}");
        let log = std::fs::read_to_string(own.path().join(log::FILE)).unwrap();
        assert!(!log.contains("anna"), "{log}");
        launcher.settings_open = true;
        press(&mut launcher, "Copy details", "details");
        assert!(launcher.copied);
        press(&mut launcher, "Close", "details-copied");
        assert!(!launcher.copied && !launcher.settings_open);
    }

    #[test]
    fn a_problem_is_reported_by_a_press_alone() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        signed_in(&mut launcher, "anna");
        let _ = launcher.update(Message::Mods(mods::Message::Mine(Err("No, anna.".into()))));
        launcher.settings_open = true;
        let sees = |launcher: &Launcher, words: &str| {
            let mut window: Simulator<Message> = Simulator::new(view::view(launcher));
            window.find(words).is_ok()
        };
        assert!(!sees(&launcher, "Report a problem"), "an older server takes none");
        launcher.info.as_mut().unwrap().bug_reports = true;
        press(&mut launcher, "Report a problem", "bug-settings");
        assert!(launcher.bug.open && !launcher.settings_open);
        assert_eq!(press(&mut launcher, "Send", "bug-empty"), 0, "nothing is written");
        let _ = launcher.update(Message::Bug(bug::tests::written("It stops.")));
        let enter = keyboard::Event::KeyPressed {
            key: Key::Named(Named::Enter),
            modified_key: Key::Named(Named::Enter),
            physical_key: keyboard::key::Physical::Code(keyboard::key::Code::Enter),
            location: keyboard::Location::Standard,
            modifiers: keyboard::Modifiers::empty(),
            text: None,
            repeat: false,
        };
        let _ = launcher.update(Message::Key(enter));
        assert!(!launcher.bug.sending && launcher.games.is_empty(), "Enter sends nothing");
        let report = serde_json::to_value(launcher.bug.report().unwrap()).unwrap();
        let details = report["details"].as_str().unwrap();
        assert!(details.contains("error: No, (account)."), "{details}");
        assert!(!details.contains("anna"), "{details}");

        press(&mut launcher, "Send", "bug-written");
        assert!(launcher.bug.sending);
        let server = launcher.server.clone().unwrap();
        // Its key is kept though the page was closed meanwhile.
        let _ = launcher.update(Message::Bug(bug::Message::Close));
        let went = |server: &str, key: &str| {
            bug::Message::Went(server.into(), "It stops.".into(), Ok(key.into()))
        };
        let _ = launcher.update(Message::Bug(went(&server, "k1")));
        let _ = launcher.update(Message::Bug(went("https://other.invalid", "k2")));
        assert_eq!(launcher.bug.keys(), ["k1"]);
        let _ = launcher.update(Message::Bug(bug::Message::Open));
        let keys = launcher.bug.keys();
        assert_eq!(keys, ["k1"]);
        let stand = |state, answer: Option<&str>| {
            Ok(vec![bug::Stand { state, answer: answer.map(str::to_owned) }])
        };
        let told = stand(bug::State::Fixed, Some("Update the launcher."));
        let _ = launcher.update(Message::Bug(bug::Message::Stand(keys.clone(), told)));
        assert!(sees(&launcher, "Fixed") && sees(&launcher, "Answer: Update the launcher."));
        let _ = launcher.update(Message::Bug(bug::tests::written("Again.\nAnd again.")));
        look_at(&mut launcher, "bug-top", "");
        press(&mut launcher, "", "bug-stands");
        let size = Size::new(1000.0, 640.0);
        let mut window = keys::tests::Window::new(view::view(&launcher), size);
        // The text, the tick, the details, Send and Close.
        assert_eq!(window.stops(true), 5);
        drop(window);

        let told = stand(bug::State::Gone, None);
        let _ = launcher.update(Message::Bug(bug::Message::Stand(keys, told)));
        assert!(sees(&launcher, "No longer kept"));
        let kept = Settings::load(own.path()).bugs;
        assert_eq!(kept.iter().map(|sent| sent.key.as_str()).collect::<Vec<_>>(), ["k2"]);
    }

    #[test]
    fn news_come_while_it_is_open() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        signed_in(&mut launcher, "anna");
        launcher.games.push(Game::running("anna"));
        let server = launcher.server.clone().unwrap();
        let info = launcher.info.clone().unwrap();
        let mut look = |server: &str, info: Result<ServerInfo, String>, newer: Option<&str>| {
            let newer = Ok(newer.map(str::to_owned));
            let _ = launcher.update(Message::Looked(server.into(), info.map(Box::new), newer));
            launcher.trouble.is_none() && launcher.games.len() == 1
        };
        assert!(look(&server, Err("The server cannot be reached.".into()), None));
        let news = ServerInfo { notice: Some("Hello.".into()), ..info.clone() };
        assert!(look("https://other.example.org", Ok(news.clone()), None));
        assert!(look(&server, Ok(news.clone()), Some("2030.01.01a")));
        assert_eq!(launcher.info.as_ref(), Some(&news), "the other server's answer came too late");
        assert!(matches!(launcher.files, Files::Ready));
        press(&mut launcher, "", "news");

        let list = |build: &str| Arc::new(FileList { build: build.into(), files: Vec::new() });
        let lacks = Lacks { files: 2, bytes: 2_000_000, ..Lacks::default() };
        launcher.files = Files::Fetching;
        let files = Some("https://files.example.org".to_owned());
        let build = ServerInfo { build: "Y".into(), files, ..news };
        let answer = Message::Looked(server, Ok(Box::new(build)), Ok(None));
        let _ = launcher.update(answer);
        assert!(matches!(launcher.files, Files::Fetching) && launcher.newer.is_none());
        let _ = launcher.update(Message::Fetched(Ok(())));
        assert!(matches!(launcher.files, Files::Checking));
        let _ = launcher.update(Message::Checked(Ok((list("X"), lacks))));
        assert!(matches!(launcher.files, Files::Checking), "that was the build before");
        let _ = launcher.update(Message::Checked(Ok((list("Y"), lacks))));
        assert_eq!(press(&mut launcher, "Update", "new-build"), 1);
        assert_eq!(launcher.games.len(), 1);
        assert!(launcher.trouble.as_ref().is_some_and(|(_, why)| why.contains("Close the game")));
    }

    #[test]
    fn the_game_goes_along_to_another_folder() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        let (from, to) = (own.path().join("Game"), own.path().join("Other"));
        files::write_made(&from, files::Made::Folder).unwrap();
        let full = own.path().join("full");
        std::fs::create_dir(&full).unwrap();
        std::fs::write(full.join("diary.txt"), "").unwrap();
        launcher.settings_open = true;
        let _ = launcher.update(Message::Folder(Some(full)));
        press(&mut launcher, "Cancel", "move-not");
        assert!(launcher.moving.is_none() && launcher.folder() == from);
        let _ = launcher.update(Message::Folder(Some(to.clone())));
        press(&mut launcher, "Move the game", "move");
        assert!(matches!(launcher.files, Files::Moving) && !launcher.settings_open);
        press(&mut launcher, "", "moving");
        wait_for(&to.join(play::EXE));
        let _ = launcher.update(Message::Moved(from.clone(), to.clone(), Ok(false)));
        assert_eq!(launcher.folder(), to);
        assert_eq!(Settings::load(own.path()).folder, Some(to));
        assert!(!from.exists() && launcher.trouble.is_none());
    }

    #[test]
    fn it_dresses_for_the_season() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        signed_in(&mut launcher, "anna");
        let plain = launcher.theme.clone();
        launcher.settings_open = true;
        press(&mut launcher, "Snowfest", "season-settings");
        assert_eq!(Settings::load(own.path()).theme, Pick::One(&seasons::ALL[13]));
        assert!(launcher.theme != plain && !launcher.moves(), "Settings lie over it");
        press(&mut launcher, "Automatic", "season-snowfest-settings");
        let mut info = launcher.info.clone().unwrap();
        for (theme, shown) in [("shadowseve", "shadowseve"), ("lunar", "lunar"), ("other", "")] {
            info.theme = Some(theme.into());
            let _ = launcher.update(Message::Looked(
                launcher.server.clone().unwrap(),
                Ok(Box::new(info.clone())),
                Ok(None),
            ));
            let year = seasons::of_the_year(chrono::Utc::now()).key;
            let shown = if shown.is_empty() { year } else { shown };
            assert_eq!(launcher.season.map(|season| season.key), Some(shown));
        }
        launcher.settings_open = false;
        launcher.still = false;
        assert!(launcher.moves());
        let _ = launcher.update(Message::Unfocused);
        assert!(!launcher.moves());
        launcher.unfocused = false;
        launcher.games.push(play::Game::running("anna"));
        assert!(!launcher.moves());
        launcher.games.clear();
        let size = Size::new(1000.0, 640.0);
        for season in &seasons::ALL {
            for (shade, name) in [(Shade::Dark, "dark"), (Shade::Light, "light")] {
                let _ = launcher.update(Message::Shade(shade));
                let _ = launcher.update(Message::Theme(Pick::One(season)));
                let theme = launcher.theme.clone();
                let name = format!("season-{}-{name}", season.key);
                keys::tests::Window::new(view::view(&launcher), size).save(&theme, &name);
            }
        }
    }

    #[test]
    fn picked_accounts_start_together() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        for name in ["anna", "bert", "carl"] {
            signed_in(&mut launcher, name);
        }
        for name in ["anna", "bert"] {
            let _ = launcher.update(Message::Together(name.into(), true));
        }
        assert_eq!(launcher.together(), ["anna", "bert"]);
        // Any program does that takes the game's arguments and ends.
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let exe = launcher.folder().join(play::EXE);
        std::fs::remove_file(&exe).unwrap();
        std::fs::copy(system.join("System32/where.exe"), &exe).unwrap();
        press(&mut launcher, "Play 2 together", "together");
        let names: Vec<&str> = launcher.games.iter().map(|game| game.name.as_str()).collect();
        assert_eq!(names, ["anna", "bert"]);
        assert!(launcher.queue.is_empty() && launcher.together().is_empty());
        assert!(!launcher.then_arrange, "the windows are arranged");

        // A kept sign-in is answered later: the windows wait for the last one.
        launcher.games.truncate(1);
        launcher.then_arrange = true;
        launcher.then_play = true;
        launcher.signing_in = true;
        let _ = launcher.update(Message::Tick);
        assert!(launcher.then_arrange);
        launcher.games = vec![play::Game::running("anna")];
        let _ = launcher.update(Message::SignedIn(Ok(Box::new(play::signed("bert")))));
        assert_eq!(launcher.games.len(), 2);
        assert!(!launcher.then_arrange, "the windows are arranged");

        // The first has to type its password: the second waits for another try.
        launcher.games.clear();
        launcher.passing.retain(|session| session.signed.name != "anna");
        let server = launcher.server.clone().unwrap();
        launcher.settings.add_account(&server, "anna");
        let _ = launcher.update(Message::PlayTogether);
        assert!(launcher.games.is_empty() && launcher.queue.is_empty() && launcher.asks_name());
    }

    #[test]
    fn mods_that_break_a_rule_are_named_before_a_game_starts() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        for name in ["anna", "bert"] {
            signed_in(&mut launcher, name);
        }
        let system = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        let exe = launcher.folder().join(play::EXE);
        std::fs::remove_file(&exe).unwrap();
        std::fs::copy(system.join("System32/where.exe"), &exe).unwrap();
        let rules = r#"[{"name": "Bright Hat", "why": "It hides players.", "path": "ui/a"}]"#;
        launcher.info.as_mut().unwrap().banned_mods = serde_json::from_str(rules).unwrap();
        let folder = launcher.folder();
        let signed = || Box::new(play::signed("anna"));

        launcher.queue = ["anna".to_owned(), "bert".to_owned()].into();
        let _ = launcher.update(Message::Tick);
        assert!(launcher.signing_in && launcher.checking_mods && launcher.games.is_empty());
        assert_eq!(launcher.queue.len(), 1, "the next one waits");
        press(&mut launcher, "", "rules-checking");
        let _ = launcher.update(Message::Play("bert".into()));
        assert!(launcher.games.is_empty());

        let broken = Broken {
            file: folder.join("mods/a.tmod"),
            name: "Bright Hat".into(),
            why: "It hides players.".into(),
        };
        let checked = Ok((vec![broken], None));
        let _ = launcher.update(Message::ModsChecked(signed(), folder.clone(), checked));
        assert!(launcher.games.is_empty() && launcher.queue.is_empty() && !launcher.signing_in);
        let (_, why) = launcher.trouble.clone().unwrap();
        assert!(why.starts_with("Example does not allow Bright Hat"), "{why}");
        press(&mut launcher, "", "rules-broken");

        let _ = launcher.update(Message::Play("anna".into()));
        assert!(launcher.checking_mods && launcher.trouble.is_none());
        let checked = Ok((Vec::new(), Some("The Mods hub cannot be reached.".into())));
        let _ = launcher.update(Message::ModsChecked(signed(), folder, checked));
        assert_eq!(launcher.games.len(), 1);

        // Without mods there is nothing to check.
        let _ = launcher.update(Message::PlayBare("bert".into()));
        assert!(!launcher.checking_mods);
        assert_eq!(launcher.games.len(), 2);
    }

    #[test]
    fn the_next_build_is_fetched_only_in_peace() {
        use ahead::State;
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        let next = |launcher: &mut Launcher, build: Option<&str>| {
            launcher.info.as_mut().unwrap().next_build = build.map(str::to_owned);
            let _ = launcher.update(Message::Shade(Shade::Dark));
        };
        next(&mut launcher, Some("Y"));
        assert!(launcher.ahead.state == State::Idle, "the server hands out no files");
        launcher.info.as_mut().unwrap().files = Some("http://127.0.0.1:1".into());
        next(&mut launcher, Some("X"));
        assert!(launcher.ahead.state == State::Idle, "it is the build played now");
        launcher.games.push(Game::running("anna"));
        next(&mut launcher, Some("Y"));
        assert!(launcher.ahead.state == State::Idle, "a game runs");
        launcher.games.clear();
        next(&mut launcher, Some("Y"));
        assert!(launcher.ahead.state == State::Getting);

        let progress = Arc::clone(&launcher.ahead.progress);
        look_at(&mut launcher, "ahead-looking", "main");
        progress.total.store(900_000_000, Ordering::Relaxed);
        progress.done.store(120_000_000, Ordering::Relaxed);
        look_at(&mut launcher, "ahead-getting", "main");
        launcher.games.push(Game::running("anna"));
        let _ = launcher.update(Message::Tick);
        assert!(progress.stopped() && launcher.ahead.state == State::Idle);
        launcher.games.clear();
        let _ = launcher.update(Message::Tick);
        assert!(launcher.ahead.state == State::Getting);

        let progress = Arc::clone(&launcher.ahead.progress);
        let _ = launcher.update(Message::AheadEnded(progress, Ok(())));
        assert!(launcher.ahead.state == State::Done);
        look_at(&mut launcher, "ahead-done", "main");
        launcher.settings_open = true;
        let label = "Download the next version of the game while you are not playing";
        press(&mut launcher, label, "ahead-off");
        assert!(launcher.ahead.state == State::Idle && !Settings::load(own.path()).ahead);
        press(&mut launcher, label, "ahead-on");
        assert!(launcher.ahead.state == State::Getting);
        launcher.settings_open = false;

        let list = Arc::new(FileList { build: "Y".into(), files: Vec::new() });
        let lacks = Lacks { files: 3, ..Lacks::default() };
        launcher.info.as_mut().unwrap().build = "Y".into();
        let _ = launcher.update(Message::Checked(Ok((list, lacks))));
        assert!(launcher.ahead.state == State::Idle);
        let mut window = iced_test::simulator(view::view(&launcher));
        assert!(window.find("The new version of the game is already downloaded.").is_ok());
    }

    #[test]
    fn discord_is_told_only_when_the_player_wants_it() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        let has = |launcher: &Launcher| {
            let mut window = iced_test::simulator(view::view(launcher));
            window.find("Show \"Playing on Example\" on Discord").is_ok()
        };
        launcher.settings_open = true;
        assert!(!has(&launcher), "the server has no application");
        launcher.info.as_mut().unwrap().discord_app = Some("123456789012345678".into());
        assert!(has(&launcher) && !launcher.settings.discord);
        launcher.games.push(Game::running("anna"));
        let _ = launcher.update(Message::Shade(Shade::Dark));
        assert_eq!(launcher.discord.now(), None);
        press(&mut launcher, "Show \"Playing on Example\" on Discord", "discord-off");
        assert_eq!(launcher.discord.now().map(|status| status.server.as_str()), Some("Example"));
        assert!(Settings::load(own.path()).discord);
        press(&mut launcher, "", "discord-on");
        launcher.games.clear();
        let _ = launcher.update(Message::Tick);
        assert_eq!(launcher.discord.now(), None, "no game runs");
    }

    #[test]
    fn games_of_several_servers_run_side_by_side() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        let first = launcher.server.clone().unwrap();
        launcher.settings.server = Some(first.clone());
        launcher.save();
        launcher.info.as_mut().unwrap().discord_app = Some("123456789012345678".into());
        launcher.settings.discord = true;
        signed_in(&mut launcher, "anna");
        launcher.games.push(Game::running("anna"));
        let info = launcher.info.clone().unwrap();

        launcher.settings_open = true;
        let size = Size::new(1000.0, 640.0);
        let mut window = keys::tests::Window::new(view::view(&launcher), size);
        for _ in 0..40 {
            window.tab(true);
            window.tap(Named::Space);
        }
        let messages = std::mem::take(&mut window.messages);
        drop(window);
        assert!(messages.iter().any(|message| matches!(message, Message::AddServer(true))));
        let _ = launcher.update(Message::AddServer(true));
        assert!(launcher.server.is_none() && launcher.games.is_empty() && !launcher.settings_open);
        press(&mut launcher, "", "servers-add");

        // One that does not answer is not kept.
        let second = format!("https://second-{}.invalid", std::process::id());
        launcher.typed_server.clone_from(&second);
        let _ = launcher.update(Message::Connect);
        let _ = launcher.update(Message::Server(Err("The server cannot be reached.".into())));
        assert!(launcher.server.is_none() && launcher.adding_server);
        assert_eq!(launcher.settings.servers().len(), 1);

        let _ = launcher.update(Message::Connect);
        let other = ServerInfo { name: "Second".into(), files: None, discord_app: None, ..info };
        let _ = launcher.update(Message::Server(Ok(Box::new(other.clone()))));
        assert_eq!(launcher.settings.servers(), [first.clone(), second.clone()]);
        assert_ne!(launcher.folder(), own.path().join("Game"));
        assert!(launcher.accounts().is_empty() && !launcher.plays("anna"));
        assert_eq!(launcher.discord.now().map(|status| status.server.as_str()), Some("Example"));
        signed_in(&mut launcher, "anna");
        assert!(!launcher.plays("anna"), "the same name at another server");
        launcher.games.push(Game::running("anna"));
        launcher.remember();
        press(&mut launcher, "", "servers-second");
        let late = Message::Banners(first.clone(), vec![Handle::from_rgba(1, 1, vec![0; 4])]);
        let _ = launcher.update(late);
        assert!(launcher.banners.is_empty(), "the other server's banner");

        // Both are found again by the next launcher, which opens the server that was open.
        let next = Launcher::new(own.path().to_owned());
        assert_eq!(next.server.as_ref(), Some(&second));
        assert_eq!((next.games.len(), next.away[&first].games.len()), (1, 1));
        drop(next);

        let _ = launcher.update(Message::OpenServer(first.clone()));
        assert_eq!((launcher.games.len(), launcher.accounts()), (1, vec!["anna"]));
        assert_eq!(launcher.folder(), own.path().join("Game"));
        assert!(!launcher.may_switch(), "it asks the server first");
        let _ = launcher.update(Message::OpenServer(second.clone()));
        assert_eq!(launcher.server.as_ref(), Some(&first));

        let _ = launcher.update(Message::Server(Err("The server cannot be reached.".into())));
        let _ = launcher.update(Message::OpenServer(second.clone()));
        let _ = launcher.update(Message::Server(Ok(Box::new(other))));
        launcher.games.clear();
        launcher.settings_open = true;
        assert!(launcher.may_leave());
        for (shade, name) in [(Shade::Dark, "dark"), (Shade::Light, "light")] {
            let _ = launcher.update(Message::Shade(shade));
            let theme = launcher.theme.clone();
            for (open, page) in [(true, "settings"), (false, "play")] {
                launcher.settings_open = open;
                let mut window =
                    keys::tests::Window::new(view::view(&launcher), Size::new(820.0, 512.0));
                window.show("leave");
                window.save(&theme, &format!("servers-{page}-{name}"));
            }
        }
        let known = launcher.settings.clone();
        for n in 0..4 {
            launcher.settings.open_server(&format!("https://a-long-address-{n}.example.org"));
        }
        launcher.settings.current.clone_from(&known.current);
        launcher.newer = Some("2030.01.01a".into());
        let least = Size::new(820.0, 512.0);
        keys::tests::Window::new(view::view(&launcher), least)
            .save(&launcher.theme, "servers-many");
        launcher.files = Files::Fetching;
        keys::tests::Window::new(view::view(&launcher), least)
            .save(&launcher.theme, "servers-busy");
        assert!(!launcher.may_switch());
        launcher.files = Files::Unknown;
        launcher.settings = known;
        let _ = launcher.update(Message::LeaveServer);
        assert_eq!(launcher.settings.servers(), std::slice::from_ref(&first));
        assert_eq!((launcher.server.as_ref(), launcher.games.len()), (Some(&first), 1));
    }

    #[test]
    fn an_added_server_outlives_the_first_one() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        let first = launcher.server.clone().unwrap();
        launcher.settings.server = Some(first.clone());
        let second = "https://second.invalid".to_owned();
        launcher.settings.open_server(&second);
        launcher.settings.open_server(&first);
        let info = ServerInfo { files: None, ..launcher.info.clone().unwrap() };
        let _ = launcher.update(Message::LeaveServer);
        assert_eq!(launcher.server.as_ref(), Some(&second));
        let folder = launcher.folder();
        assert_ne!(folder, own.path().join("Game"));

        let _ = launcher.update(Message::Server(Ok(Box::new(info))));
        assert_eq!(launcher.settings.servers(), std::slice::from_ref(&second));
        assert_eq!(launcher.folder(), folder, "its game stays where it is");

        let _ = launcher.update(Message::AddServer(true));
        launcher.typed_server = "Second.INVALID".into();
        let _ = launcher.update(Message::Connect);
        assert_eq!(launcher.server.as_ref(), Some(&second), "the one that is there");
        assert_eq!(launcher.settings.servers().len(), 1);
    }

    #[test]
    fn a_kept_sign_in_is_waited_for() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        launcher.signing_in = true;
        launcher.queue = ["anna".to_owned(), "bert".to_owned()].into();
        launcher.then_arrange = true;
        let _ = launcher.update(Message::Tick);
        assert_eq!(launcher.queue.len(), 2);
        let _ = launcher.update(Message::SignedIn(Err(Refused::Failed("No.".into()))));
        assert!(launcher.queue.is_empty() && !launcher.then_arrange, "it stops the rest");
    }

    #[test]
    fn screenshots_have_a_tab() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        signed_in(&mut launcher, "anna");
        let folder = own.path().join("shots");
        std::fs::create_dir(&folder).unwrap();
        shots::tests::fill(&folder, 7);
        launcher.shots = shots::tests::at(&folder);
        press(&mut launcher, "Screenshots", "shots-before");
        assert!(launcher.shots.open && !launcher.mods_open);
        launcher.shots.load();
        press(&mut launcher, "Play", "shots");
        assert!(!launcher.shots.open);
    }

    #[test]
    fn home_shows_what_goes_on() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        let sees = |launcher: &Launcher, words: &str| {
            let mut window: Simulator<Message> = Simulator::new(view::view(launcher));
            window.find(words).is_ok()
        };
        assert!(!sees(&launcher, "Home"), "this server names no API");
        let api = "https://trv.example.org";
        let info = launcher.info.as_mut().unwrap();
        info.api = Some(api.into());
        info.notice = Some("The server restarts tonight at 22:00.".into());
        press(&mut launcher, "Home", "home-before");
        assert!(launcher.at_home());
        let said = |said| Message::Home(home::Message::Said(api.into(), said));
        let _ = launcher.update(said(home::tests::full()));
        let posted = |title: &str, kind: &str| crate::server::Post {
            title: title.into(),
            kind: kind.into(),
            posted_at: Some("2026-12-24T11:00:00Z".into()),
            url: "https://example.org/news/1".into(),
        };
        let news =
            vec![posted("Winter has come", "news"), posted("Delves reopened", "patch_notes")];
        launcher.info.as_mut().unwrap().news = news;
        look_at(&mut launcher, "home", "");
        for shown in [
            "Winter has come",
            "Delves reopened",
            "12 players online",
            "Gem Day",
            "Snowfest",
            "Lunar New Year",
        ] {
            assert!(sees(&launcher, shown), "{shown}");
        }
        keys::tests::each_look(|shade, size, look| {
            let _ = launcher.update(Message::Shade(shade));
            let theme = launcher.theme.clone();
            let mut window = keys::tests::Window::new(view::view(&launcher), size);
            window.end(home::LIST);
            window.save(&theme, &format!("home-end-{look}"));
        });
        assert!(sees(&launcher, "Highest Delve Depth"));
        assert!(sees(&launcher, "1. Amy, 2. Bert, 3. Cleo") && !sees(&launcher, "Nobody's"));
        assert!(!sees(&launcher, "A Sale") && !sees(&launcher, "Later Day"));
        // The fullest that the tabs get.
        launcher.newer = Some("2026.12.31".into());
        launcher.mods.newer.insert("a".into(), mods::tests::a_newer());
        let _ = launcher.update(said(home::tests::bad()));
        look_at(&mut launcher, "home-full", "");
        launcher.home.open = false;
        look_at(&mut launcher, "play-newer", "");
        launcher.home.open = true;
        (launcher.newer, launcher.files) = (None, Files::Ready);
        for event in iced_test::simulator::tap_key(Named::Enter, None) {
            if let iced::Event::Keyboard(event) = event {
                let _ = launcher.key(&event);
            }
        }
        assert!(!launcher.signing_in && launcher.trouble.is_none(), "Enter starts no game here");
        launcher.info.as_mut().unwrap().notice = None;
        launcher.info.as_mut().unwrap().news.clear();
        let _ = launcher.update(said(home::Said::default()));
        press(&mut launcher, "Look again", "home-nothing");
        press(&mut launcher, "Play", "home-asking");
        assert!(!launcher.at_home());
        press(&mut launcher, "Home", "home-again");
        launcher.info.as_mut().unwrap().api = None;
        assert!(!launcher.at_home() && sees(&launcher, "Sign in"), "the tab went");
    }

    #[test]
    fn the_window_comes_back_as_it_was() {
        let own = tempfile::tempdir().unwrap();
        for text in [TextSize::Normal, TextSize::Large, TextSize::Larger] {
            let mut launcher = Launcher::new(own.path().to_owned());
            launcher.settings.text = text;
            let factor = text.factor();
            // As iced tells them: in units that grow with the text.
            let _ = launcher.update(Message::Placed(Point::new(-300.0 / factor, 40.0 / factor)));
            let size = Size::new(1200.0 / factor, 800.0 / factor);
            let _ = launcher.update(Message::Sized(size));
            let _ = launcher.update(Message::Placed(Point::new(-32_000.0, -32_000.0)));
            let _ = launcher.update(Message::Sized(Size::ZERO));
            let _ = launcher.update(Message::Closing(false));
            let settings = Settings::load(own.path());
            let window = first_window(&settings);
            let near = |a: f32, b: f32| (a - b).abs() < 0.1;
            assert!(near(window.size.width, size.width) && near(window.size.height, size.height));
            let window::Position::Specific(at) = window.position else { panic!("not placed") };
            assert!(near(at.x, -300.0) && near(at.y, 40.0));

            let mut launcher = Launcher::new(own.path().to_owned());
            let _ = launcher.update(Message::Placed(Point::new(-8.0, -8.0)));
            let _ = launcher.update(Message::Sized(Size::new(1920.0, 1000.0)));
            // Anything that is saved meanwhile keeps the size from before.
            let _ = launcher.update(Message::Shade(Shade::Dark));
            let _ = launcher.update(Message::Closing(true));
            let place = Settings::load(own.path()).place.unwrap();
            assert!(place.maximized && near(place.size.0, 1200.0) && place.at.unwrap().0 < -200.0);
        }
    }

    #[test]
    fn the_keyboard_reaches_everything() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        let stops = |launcher: &Launcher, over| {
            let size = Size::new(1000.0, 640.0);
            keys::tests::Window::new(view::view(launcher), size).stops(over)
        };
        // Four tabs, two fields, the tick, "Create an account" and Settings.
        assert_eq!(stops(&launcher, false), 9);
        signed_in(&mut launcher, "anna");
        signed_in(&mut launcher, "bert");
        // Four tabs, four for each account, "Add an account", Play and Settings.
        assert_eq!(stops(&launcher, false), 15);
        launcher.settings_open = true;
        let size = Size::new(1000.0, 640.0);
        let theme = launcher.theme.clone();
        let mut window = keys::tests::Window::new(view::view(&launcher), size);
        window.tab(true);
        window.save(&theme, "keys-settings");
        for _ in 0..45 {
            window.tab(true);
            window.tap(Named::Space);
        }
        let messages = std::mem::take(&mut window.messages);
        drop(window);
        assert!(messages.iter().any(|message| matches!(message, Message::CloseSettings)));
        assert!(!messages.iter().any(|message| matches!(message, Message::Main)));
        launcher.settings_open = false;
        let mut window = keys::tests::Window::new(view::view(&launcher), size);
        for _ in 0..10 {
            window.tab(false);
        }
        window.save(&theme, "keys-main");
    }

    #[test]
    fn it_is_light_and_large_when_asked() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        signed_in(&mut launcher, "anna");
        launcher.settings_open = true;
        press(&mut launcher, "Light", "look-dark");
        press(&mut launcher, "Larger", "look-light");
        let kept = Settings::load(own.path());
        assert_eq!((kept.shade, kept.text), (Shade::Light, TextSize::Larger));
        for (open, name) in [(true, "least-settings"), (false, "least")] {
            launcher.settings_open = open;
            let least = least_size(TextSize::Larger);
            let size = Size::new(least.width / 1.25, least.height / 1.25);
            let theme = launcher.theme.clone();
            keys::tests::Window::new(view::view(&launcher), size).save(&theme, name);
        }
    }

    #[test]
    fn the_download_tells_its_speed() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        launcher.files = Files::Fetching;
        launcher.progress.total.store(100_000_000, Ordering::Relaxed);
        launcher.progress.done.store(40_000_000, Ordering::Relaxed);
        *files::lock(&launcher.progress.file) = "blueprints/some_file.blueprint".into();
        let now = Instant::now();
        let before = now.checked_sub(Duration::from_secs(4)).unwrap();
        launcher.pace = [(before, 20_000_000), (now, 40_000_000)].into();
        assert_eq!(launcher.speed(), Some((5_000_000, 12)));
        press(&mut launcher, "Stop", "fetching");
        assert!(launcher.progress.stop.load(Ordering::Relaxed));
        launcher.pace.pop_back();
        assert_eq!(launcher.speed(), None);
    }

    #[test]
    fn a_code_is_asked_after_the_password() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        launcher.name = "anna".into();
        launcher.password = "old horse 1".into();
        let asks = |mailed, why: &str| {
            Message::SignedIn(Err(Refused::Code {
                mailed,
                wrong: why.contains("not right"),
                why: why.into(),
            }))
        };
        let _ = launcher.update(asks(true, "Type the code that we mailed to you."));
        assert!(!launcher.typed_both() && launcher.password == "old horse 1");
        press(&mut launcher, "Send another code", "code");
        assert!(launcher.signing_in);
        let _ = launcher.update(asks(false, "That code is not right."));
        let _ = launcher.update(Message::CodeTyped("123456".into()));
        assert!(launcher.typed_both());
        press(&mut launcher, "Back", "app-code");
        assert!(launcher.asks_code.is_none() && launcher.password.is_empty());
        let _ = launcher.update(asks(false, "Type the code from your authenticator app."));
        signed_in(&mut launcher, "anna");
        assert!(launcher.asks_code.is_none() && !launcher.asks_name());
    }

    #[test]
    fn a_refused_password_forgets_no_account() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        signed_in(&mut launcher, "anna");
        let _ = launcher.update(Message::AddAccount);
        let refused = Refused::Told("Wrong name or password.".into());
        let _ = launcher.update(Message::SignedIn(Err(refused)));
        assert!(launcher.asks_name());
        press(&mut launcher, "Back", "refused");
        assert_eq!(launcher.accounts(), ["anna"]);
    }

    #[test]
    fn a_mod_file_goes_to_the_accounts_picked() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        let game = own.path().join("Game");
        signed_in(&mut launcher, "anna");
        signed_in(&mut launcher, "bert");
        let file = own.path().join("hat.tmod");
        std::fs::write(&file, "hat").unwrap();
        let _ = launcher.update(Message::Files(vec![own.path().join("notes.txt")]));
        assert!(launcher.assign.is_none() && launcher.mods.trouble.is_some());
        let _ = launcher.update(Message::Files(vec![file.clone()]));
        press(&mut launcher, "Shared mods", "assign");
        press(&mut launcher, "anna, which plays with the shared mods now", "assign-none");
        press(&mut launcher, "Add", "assign-anna");
        assert!(launcher.assign.as_ref().is_some_and(|asked| asked.working));
        let anna = Some("anna".to_owned());
        let annas = apart::folder(&game, "anna").join("mods/hat.tmod");
        wait_for(&annas);
        let _ = launcher.update(Message::Assigned(vec!["anna".to_owned()], Ok(())));
        assert!(launcher.has_own_mods("anna") && !launcher.has_own_mods("bert"));
        assert!(!game.join("mods/hat.tmod").exists());
        let _ = launcher.update(Message::AssignMod(annas.display().to_string()));
        assert_eq!(launcher.assign.as_ref().unwrap().picked, [anna].into());
        press(&mut launcher, "Back", "assigned");
        assert!(launcher.assign.is_none());
    }

    #[test]
    fn an_account_gets_its_own_mods() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        let game = own.path().join("Game");
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::write(game.join("mods/a.txt"), "").unwrap();
        signed_in(&mut launcher, "anna");
        signed_in(&mut launcher, "bert");
        press(&mut launcher, "Mods", "tabs");
        press(&mut launcher, "anna", "shared");
        assert!(launcher.shares_mods());
        assert_eq!(launcher.folder_of("anna").unwrap(), game);
        press(&mut launcher, "Give it mods of its own", "give");
        assert!(launcher.parting);
        wait_for(&apart::folder(&game, "anna").join("mods/a.txt"));
        let _ = launcher.update(Message::Parted("anna".into(), Ok(())));
        assert!(!launcher.shares_mods() && !launcher.parting);
        let annas = launcher.folder_of("anna").unwrap();
        assert!(annas != game && annas.join("mods/a.txt").exists());
        assert_eq!(launcher.folder_of("bert").unwrap(), game);
        assert!(
            Settings::load(own.path()).has_own_mods(launcher.server.as_deref().unwrap(), "anna")
        );
        press(&mut launcher, "Use the shared mods instead", "own");
        assert_eq!(launcher.folder_of("anna").unwrap(), game);
        assert!(annas.join("mods/a.txt").exists(), "kept for another time");
    }

    /// What the server's account page tells of `anna`.
    const ABOUT: &str = r#"{"number": 41, "login_name": "anna", "name": "Hero_One",
        "called": "Hero_One", "approved": true, "member_since": 1750000000, "last_login": 1766000000,
        "mastery": 212, "credits": 1250, "cubits": 48210, "mails": true,
        "email": "player@example.org", "two_factor_on": true, "public_profile": false,
        "clubs": [{"name": "Example Club", "rank": "Officer"}],
        "logins": [{"made": 1766000000, "address": "2001:db8:1234:5678:9abc:def0:1234:5678",
            "first_used": null, "ends": 4000000000}],
        "apps": [{"app": 3, "name": "Example Tracker", "sees": ["Your In-Game Name"],
            "allowed": 1766000000, "last_used": null}],
        "pages": [{"title": "Rules", "path": "/rules"}]"#;

    fn page_ready(own: &std::path::Path) -> Launcher {
        let mut launcher = ready(own);
        launcher.info.as_mut().unwrap().account = true;
        signed_in(&mut launcher, "anna");
        let _ = launcher.update(Message::Account(account::Message::Show));
        launcher
    }

    /// Lets the server answer `act` for `name` with this JSON.
    fn answers(launcher: &mut Launcher, name: &str, act: account::Act, json: &str) {
        launcher.account.working = Some(act);
        let mut whom = launcher.account.whom(launcher.server.as_deref().unwrap());
        whom.name = name.into();
        let answer = Ok(serde_json::from_str(json).unwrap());
        let had_token = act.ends_sign_ins();
        let (kept, ended) = (Some("kept-0a1b2c3d".into()), launcher.account.ending.clone());
        let reply = account::Reply { whom, act, had_token, kept, ended, answer };
        let _ = launcher.update(Message::Account(account::Message::Replied(reply)));
    }

    /// Opens the page of `anna`, with `more` told of the account.
    fn opened(launcher: &mut Launcher, more: &str) {
        let json = format!(r#"{{"outcome":"done","session":"s","account":{ABOUT}{more}}}}}"#);
        answers(launcher, "anna", account::Act::Open, &json);
        assert!(launcher.account.is_signed_in());
    }

    fn escape(launcher: &mut Launcher) {
        for event in iced_test::simulator::tap_key(Named::Escape, None) {
            if let iced::Event::Keyboard(event) = event {
                let _ = launcher.key(&event);
            }
        }
    }

    fn type_in(launcher: &mut Launcher, field: account::Field, text: &str) {
        let _ = launcher.update(Message::Account(account::Message::Typed(field, text.into())));
    }

    #[test]
    fn an_older_server_offers_its_website() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = page_ready(own.path());
        launcher.info.as_mut().unwrap().account = false;
        press(&mut launcher, "", "account-older");
        let mut window: Simulator<Message> = Simulator::new(view::view(&launcher));
        window.click("Open the website").unwrap();
        let sent: Vec<Message> = window.into_messages().collect();
        assert!(
            matches!(&sent[..], [Message::Open(at)] if at == "https://example.org/signin"),
            "it opens the site"
        );
        launcher.info.as_mut().unwrap().account = true;
        answers(&mut launcher, "anna", account::Act::Open, r#"{"outcome":"absent"}"#);
        assert!(launcher.account.absent);
    }

    #[test]
    fn the_account_opens_with_password_and_code() {
        use account::{Act, Field};
        let own = tempfile::tempdir().unwrap();
        let mut launcher = page_ready(own.path());
        assert!(!launcher.account.may(Act::Open));
        type_in(&mut launcher, Field::Password, "secret words");
        assert!(launcher.account.may(Act::Open));
        let asks =
            r#"{"outcome":"code_needed","field":"code","from":"email","why":"Type the code."}"#;
        answers(&mut launcher, "anna", Act::Open, asks);
        assert_eq!(launcher.account.text(Field::Password), "secret words");
        assert!(!launcher.account.may(Act::Open));
        press(&mut launcher, "", "account-code");
        let wrong = r#"{"outcome":"wrong_code","field":"code","why":"Not right."}"#;
        type_in(&mut launcher, Field::Code, "000000");
        answers(&mut launcher, "anna", Act::Open, wrong);
        assert_eq!(launcher.account.text(Field::Code), "");
        assert_eq!(launcher.account.text(Field::Password), "secret words");
        opened(&mut launcher, "");
        assert_eq!(launcher.account.text(Field::Password), "");
        press(&mut launcher, "", "account-open");

        let ended = r#"{"outcome":"signed_out","why":"Sign in again."}"#;
        answers(&mut launcher, "anna", Act::Keep, ended);
        assert!(!launcher.account.is_signed_in() && launcher.account.about.is_none());
    }

    #[test]
    fn what_was_typed_is_forgotten() {
        use account::{Act, Field, Message as Do};
        let own = tempfile::tempdir().unwrap();
        let mut launcher = page_ready(own.path());
        opened(&mut launcher, "");
        let secrets = [Field::Password, Field::New, Field::Again, Field::Code];
        let fill = |launcher: &mut Launcher| {
            let _ = launcher.update(Message::Account(Do::Unfold(Act::Password)));
            for field in secrets {
                type_in(launcher, field, "secret");
            }
        };
        let empty =
            |launcher: &Launcher| secrets.iter().all(|f| launcher.account.text(*f).is_empty());
        fill(&mut launcher);
        assert!(!empty(&launcher));
        let wrong = r#"{"outcome":"wrong_password","field":"password","why":"Wrong."}"#;
        answers(&mut launcher, "anna", Act::Password, wrong);
        assert!(empty(&launcher) && launcher.account.unfolded == Some(Act::Password));
        fill(&mut launcher);
        escape(&mut launcher);
        assert!(empty(&launcher) && launcher.account.unfolded.is_none());
        fill(&mut launcher);
        let _ = launcher.update(Message::ShowMods(false));
        assert!(empty(&launcher) && !launcher.account.open);
    }

    /// What a newer server tells beside [`ABOUT`].
    const DEVICES: &str = r#","devices": [
        {"device": "page-1", "kind": "launcher", "name": "the account page in the LibreTRV Launcher",
            "address": "192.0.2.7", "signed_in": 1766000000, "last_used": 1766000000, "here": true},
        {"device": "page-2", "kind": "browser", "name": "Firefox on Windows",
            "address": "2001:db8:1234:5678:9abc:def0:1234:5678", "signed_in": 1766000000,
            "last_used": 1766000000, "ends": null, "here": false},
        {"device": "kept-0a1b2c3d", "kind": "launcher", "name": "the LibreTRV Launcher",
            "address": null, "signed_in": 1766000000, "last_used": 1766000000, "here": false},
        {"device": "game-1", "kind": "game", "name": "the game", "address": "192.0.2.7",
            "signed_in": 1766000000, "last_used": null, "ends": 4000000000, "here": false}],
        "history": [
        {"at": 1766000000, "what": "new_device", "says": "A new device signed in: Firefox on Windows."},
        {"at": 1750000000, "what": "sign_up", "says": "Your account was made."}]"#;

    #[test]
    fn what_a_server_switched_off_is_not_shown() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = page_ready(own.path());
        let sees = |launcher: &Launcher, words: &str| {
            let mut window = iced_test::simulator(view::view(launcher));
            window.find(words).is_ok()
        };
        let parts = ["Change name", "Your data", "Delete account"];
        opened(&mut launcher, "");
        assert!(parts.iter().all(|part| sees(&launcher, part)), "an older server");
        opened(&mut launcher, r#","features":["data_download"]"#);
        assert_eq!(parts.map(|part| sees(&launcher, part)), [false, true, false]);
        assert!(sees(&launcher, "Password"));
    }

    #[test]
    fn devices_are_signed_out_one_by_one() {
        use account::{Act, Message as Do};
        let own = tempfile::tempdir().unwrap();
        let mut launcher = page_ready(own.path());
        let sees = |launcher: &Launcher, words: &str| {
            let mut window = iced_test::simulator(view::view(launcher));
            window.find(words).is_ok()
        };
        opened(&mut launcher, "");
        assert!(sees(&launcher, "Game logins") && !sees(&launcher, "Your devices"));
        assert!(!sees(&launcher, "Security history"), "an older server");
        opened(&mut launcher, DEVICES);
        assert!(sees(&launcher, "Your devices") && !sees(&launcher, "Game logins"));
        assert!(sees(&launcher, "This launcher, which stays signed in"));
        assert!(sees(&launcher, "Your account was made."));
        look_at(&mut launcher, "account-devices", "account device game-1");

        let end = |launcher: &mut Launcher, id: &str, json: &str| {
            launcher.account.working = None;
            let _ = launcher.update(Message::Account(Do::End(id.into())));
            assert_eq!(launcher.account.working, Some(Act::End));
            answers(launcher, "anna", Act::End, json);
        };
        let gone = r#"{"outcome":"unknown","why":"That is signed out already."}"#;
        end(&mut launcher, "page-2", gone);
        assert!(sees(&launcher, "That is signed out already."));
        assert!(!sees(&launcher, "Firefox on Windows"));

        let server = launcher.server.clone().unwrap();
        launcher.passing.clear();
        launcher.settings.add_account(&server, "anna");
        let done = r#"{"outcome":"done","did":"device","said":"That device is signed out."}"#;
        end(&mut launcher, "game-1", done);
        assert_eq!(launcher.accounts(), ["anna"]);
        end(&mut launcher, "kept-0a1b2c3d", done);
        assert!(launcher.accounts().is_empty(), "it was this launcher's own");
        assert_eq!(
            launcher.account.said.as_deref(),
            Some("That device is signed out. Sign in again to play.")
        );
    }

    #[test]
    fn a_kept_sign_in_is_replaced_or_dropped() {
        use account::Act;
        let own = tempfile::tempdir().unwrap();
        let mut launcher = page_ready(own.path());
        // The tests that run beside this one have no kept sign-in.
        let server = format!("https://test-page-{}.invalid", std::process::id());
        launcher.server = Some(server.clone());
        launcher.settings.add_account(&server, "anna");
        kept::save(&server, "anna", "old").unwrap();
        opened(&mut launcher, "");
        let json =
            r#"{"outcome":"done","did":"password","said":"Changed.","session":"t","token":"new"}"#;
        // The page of another account is open by the time the answer comes.
        answers(&mut launcher, "bert", Act::Everywhere, r#"{"outcome":"refused","why":"No."}"#);
        assert_eq!(kept::load(&server, "anna").unwrap().as_str(), "old");
        answers(&mut launcher, "anna", Act::Password, json);
        assert_eq!(kept::load(&server, "anna").unwrap().as_str(), "new");
        assert_eq!(
            launcher.account.said.as_deref(),
            Some("Changed. This launcher stays signed in.")
        );
        let json = r#"{"outcome":"done","did":"everywhere","said":"Signed out."}"#;
        answers(&mut launcher, "anna", Act::Everywhere, json);
        assert!(kept::load(&server, "anna").is_none());
        assert_eq!(launcher.account.said.as_deref(), Some("Signed out. Sign in again to play."));
        assert!(launcher.accounts().is_empty() && launcher.account.is_signed_in());
    }

    #[test]
    fn recovery_codes_stay_until_they_are_kept() {
        use account::{Act, Message as Do};
        let own = tempfile::tempdir().unwrap();
        let mut launcher = page_ready(own.path());
        opened(&mut launcher, "");
        let json =
            r#"{"outcome":"done","did":"recovery","said":"Done.","codes":["AAAA-1","BBBB-2"]}"#;
        answers(&mut launcher, "anna", Act::Recovery, json);
        escape(&mut launcher);
        let _ = launcher.update(Message::ShowMods(false));
        let _ = launcher.update(Message::Account(Do::Of("bert".into())));
        let _ = launcher.update(Message::Account(Do::Show));
        assert_eq!(launcher.account.codes.len(), 2);
        press(&mut launcher, "I have kept them", "account-codes");
        assert!(launcher.account.codes.is_empty());
    }

    #[test]
    fn a_refusal_is_always_seen() {
        use account::{Act, Field, Message as Do, Spot};
        let own = tempfile::tempdir().unwrap();
        let mut launcher = page_ready(own.path());
        // The tab was left while the server looked at the password.
        let asks =
            r#"{"outcome":"code_needed","field":"code","from":"app","why":"Type the code."}"#;
        type_in(&mut launcher, Field::Password, "secret");
        launcher.account.working = Some(Act::Open);
        let _ = launcher.update(Message::ShowMods(true));
        let _ = launcher.update(Message::Account(Do::Show));
        answers(&mut launcher, "anna", Act::Open, asks);
        assert!(launcher.account.asks_code.is_none());

        opened(&mut launcher, "");
        let wrong = r#"{"outcome":"wrong_password","field":"password","why":"Wrong."}"#;
        let no_code = r#"{"outcome":"wrong_code","field":"code","why":"No code."}"#;
        let spot = |launcher: &Launcher| launcher.account.wrong.as_ref().map(|(spot, _)| *spot);
        let _ = launcher.update(Message::Account(Do::Unfold(Act::Password)));
        answers(&mut launcher, "anna", Act::Password, wrong);
        assert_eq!(spot(&launcher), Some(Spot::At(Field::Password)));
        launcher.account.working = Some(Act::Password);
        escape(&mut launcher);
        assert_eq!(launcher.account.unfolded, Some(Act::Password), "it still runs");
        let _ = launcher.update(Message::ShowMods(true));
        let _ = launcher.update(Message::Account(Do::Show));
        answers(&mut launcher, "anna", Act::Password, wrong);
        assert_eq!(spot(&launcher), Some(Spot::Under(Act::Password)));
        // 2FA came on elsewhere, so the page has no field for the code.
        let _ = launcher.update(Message::Account(Do::Unfold(Act::Delete)));
        answers(&mut launcher, "anna", Act::Delete, no_code);
        assert_eq!(spot(&launcher), Some(Spot::Under(Act::Delete)));

        launcher.account.working = Some(Act::Recovery);
        let _ = launcher.update(Message::Account(Do::Of("bert".into())));
        let _ = launcher.update(Message::Account(Do::Leave));
        assert!(launcher.account.is_signed_in(), "its codes are still to come");
    }

    #[test]
    fn a_new_name_shows_in_the_launcher() {
        let own = tempfile::tempdir().unwrap();
        let mut launcher = page_ready(own.path());
        opened(&mut launcher, "");
        assert_eq!(launcher.label("anna"), "Hero_One");
        let json = format!(
            r#"{{"outcome":"done","did":"name","said":"Changed.","account":{}}}}}"#,
            ABOUT.replace("Hero_One", "Hero_Two")
        );
        answers(&mut launcher, "anna", account::Act::Name, &json);
        assert_eq!(launcher.label("anna"), "Hero_Two");
    }

    #[test]
    fn the_account_page_fits_every_window() {
        use account::{Act, Field, Message as Do};
        let own = tempfile::tempdir().unwrap();
        let mut launcher = page_ready(own.path());
        let least = Size::new(820.0, 580.0);
        let draw = |launcher: &mut Launcher, name: &str, at: &str| {
            look_at(launcher, &format!("account-{name}"), at);
        };
        draw(&mut launcher, "sign-in", Field::Password.id());
        opened(&mut launcher, r#","two_factor":{"from":"app","recovery":7}"#);
        draw(&mut launcher, "top", "");
        for (act, name) in [
            (Act::Name, "name"),
            (Act::Password, "password"),
            (Act::Email, "email"),
            (Act::SetUp, "two-factor"),
            (Act::TurnOff, "turn-off"),
            (Act::Withdraw(3), "withdraw"),
            (Act::Delete, "delete"),
            (Act::Everywhere, "everywhere"),
        ] {
            let _ = launcher.update(Message::Account(Do::Unfold(act)));
            type_in(&mut launcher, Field::Password, "secret");
            let stops = keys::tests::Window::new(view::view(&launcher), least).stops(false);
            assert!(stops > 15, "{name}: {stops}");
            let at = [Field::Password, Field::Name].into_iter().find(|field| {
                keys::tests::Window::new(view::view(&launcher), least).show(field.id())
            });
            draw(&mut launcher, name, &at.map_or_else(|| act.id(), |at| at.id().to_owned()));
        }
        let json = r#"{"outcome":"done","did":"two-factor-begun","setting_up":{"from":"app",
            "key":"JBSW Y3DP EHPK 3PXP JBSW Y3DP EHPK 3PXP",
            "address":"otpauth://totp/Example:anna?secret=JBSWY3DPEHPK3PXPJBSWY3DPEHPK3PXP&issuer=Example"}}"#;
        answers(&mut launcher, "anna", Act::SetUp, json);
        assert!(launcher.account.setting_up.as_ref().is_some_and(|set| set.picture.is_some()));
        draw(&mut launcher, "scan", Field::SetUp.id());
        launcher.account.wrong = None;
        let json = r#"{"outcome":"done","setting_up":{"from":"email","to":"player@example.org"}}"#;
        answers(&mut launcher, "anna", Act::SetUp, json);
        draw(&mut launcher, "mailed", Field::SetUp.id());

        let more = r#","proving":"new@example.org","two_factor":{"from":"email","recovery":1}"#;
        opened(&mut launcher, more);
        draw(&mut launcher, "proving", Field::Proof.id());
        let _ = launcher.update(Message::Account(Do::Unfold(Act::Delete)));
        draw(&mut launcher, "delete-mailed", Field::Password.id());
        let _ = launcher.update(Message::Account(Do::Unfold(Act::Recovery)));
        draw(&mut launcher, "recovery", Field::Password.id());
        let _ = launcher.update(Message::Account(Do::Unfold(Act::Name)));
        type_in(&mut launcher, Field::Name, "taken");
        let (why, others) = ("Another player has that name.".to_owned(), vec!["taken_".to_owned()]);
        launcher.account.free = Some(account::Free::No { why, others });
        draw(&mut launcher, "taken", Field::Name.id());
        let codes = (0..8).map(|at| format!("ABCD-EFGH-{at:04}")).collect();
        launcher.account.codes = codes;
        draw(&mut launcher, "codes", "");
        launcher.account.codes.clear();
        opened(
            &mut launcher,
            r#","deleted_at":4000000000,
                "restrictions":[{"what":"You cannot trade","ends":4000000000},
                {"what":"You cannot chat","ends":null}]"#,
        );
        launcher.account.about.as_mut().unwrap().approved = false;
        draw(&mut launcher, "held", "");
    }
}
