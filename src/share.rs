//! Share codes: the mods that are on, named by their id and version on the Mods hub. Whoever reads
//! one sees the list, and gets those mods from the hub once they say so.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use btt_core::modfile::TroveMod;
use btt_core::{http, py};
use iced::widget::{Column, center, checkbox, column, container, row, scrollable, text_input};
use iced::{Alignment, Length, Task};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::app::{self, work};
use crate::keys::reach;
use crate::look::{self, strong, words};
use crate::mods::{self, Mine, Mods};
use crate::rules::{self, Rule};
use crate::view::{Part, link, plain, steady};
use crate::{assign, files, server};

/// Where a code is looked up; nowhere in tests.
const HUB: &str = if cfg!(test) { "http://127.0.0.1:9" } else { btt_core::KIWI_API_BASE };

const START: &str = "TRV-MODS-1:";
/// The most mods in a code, and the longest code.
const MOST: usize = 100;
const LONGEST: usize = 20_000;
/// How much of a version's SHA-256 a code has, and of its own to tell that it is whole.
const VERSION: usize = 8;
const CHECK: usize = 4;

const ANSWER_MAX: u64 = 32 * 1024 * 1024;
const MOD_MAX: u64 = 256 * 1024 * 1024;
/// The most hashes that the hub takes at once.
const HASHES: usize = 200;

/// A version of a mod on the hub.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Named {
    /// Its owner's name and its own, with a `/` between them.
    id: String,
    version: [u8; VERSION],
}

fn encode(mods: &[Named]) -> String {
    let mut body = Vec::new();
    for one in mods {
        body.push(one.id.len() as u8);
        body.extend(one.id.as_bytes());
        body.extend(one.version);
    }
    body.extend(&Sha256::digest(&body)[..CHECK]);
    format!("{START}{}", py::b64encode(&body))
}

/// `code` in letters fit for a link.
pub fn for_link(code: &str) -> String {
    let code = code.trim_start_matches(START).trim_end_matches('=');
    code.replace('+', "-").replace('/', "_")
}

/// The code that a link has in letters fit for one, and the ids of the mods in it.
pub fn of_link(code: &str) -> Option<(String, Vec<String>)> {
    let mut code = code.replace('-', "+").replace('_', "/");
    while !code.len().is_multiple_of(4) {
        code.push('=');
    }
    let code = format!("{START}{code}");
    let ids = decode(&code).ok()?.into_iter().map(|one| one.id).collect();
    Some((code, ids))
}

fn decode(code: &str) -> Result<Vec<Named>, String> {
    let code: String = code.chars().filter(|c| !c.is_whitespace() && *c != '`').collect();
    let code = code.strip_prefix(START).ok_or(t!("share.that_is_not_a_mod_code"))?;
    let whole = || {
        let body = py::b64decode(code).ok().filter(|_| code.len() < LONGEST)?;
        let (body, check) = body.split_at_checked(body.len().checked_sub(CHECK)?)?;
        (Sha256::digest(body)[..CHECK] == *check).then(|| body.to_owned())
    };
    let body = whole().ok_or(t!("share.the_code_is_not_whole_copy"))?;
    let mut rest = body.as_slice();
    let mut mods = Vec::new();
    while let Some((&long, after)) = rest.split_first() {
        let read = || {
            let (id, after) = after.split_at_checked(long.into())?;
            let (version, after) = after.split_first_chunk::<VERSION>()?;
            let id = str::from_utf8(id).ok().filter(|id| is_id(id))?.to_owned();
            Some((Named { id, version: *version }, after))
        };
        let (one, after) = read().ok_or(t!("share.the_code_names_something_that_is"))?;
        mods.push(one);
        rest = after;
    }
    if mods.is_empty() || mods.len() > MOST {
        return Err(t!("share.a_code_has_1_to_mods", most = MOST));
    }
    Ok(mods)
}

pub fn is_id(id: &str) -> bool {
    let part =
        |part: &str| !part.is_empty() && part != "." && part != ".." && !part.contains(['/', '\\']);
    id.len() <= 255
        && !id.contains(char::is_control)
        && id.split_once('/').is_some_and(|(owner, name)| part(owner) && part(name))
}

/// The start of a SHA-256 in hexadecimal.
fn version(sha256: &str) -> Option<[u8; VERSION]> {
    let digits = sha256.get(..2 * VERSION).filter(|_| sha256.len() == 64)?;
    u64::from_str_radix(digits, 16).ok().map(u64::to_be_bytes)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn read(answer: Result<http::Response, impl std::fmt::Display>) -> Result<Option<Value>, String> {
    let answer = answer.map_err(|error| t!("share.the_mods_hub_cannot_be_reached", error))?;
    match answer.status() {
        200 => {
            let bytes = http::read_bytes(answer, ANSWER_MAX).map_err(|error| error.to_string());
            let read = bytes.ok().and_then(|bytes| serde_json::from_slice(&bytes).ok());
            read.map(Some).ok_or_else(|| t!("share.the_mods_hubs_answer_cannot_be").into())
        }
        404 | 410 => Ok(None),
        status => Err(t!("share.the_mods_hub_answered_with_an", status)),
    }
}

/// The SHA-256 of every version that the hub has of the mod `id`.
pub fn releases(hub: &str, id: &str) -> Result<HashSet<String>, String> {
    let about = about(hub, id)?;
    let all = about["releases"].as_array().into_iter().flatten();
    Ok(all.map(|release| text(&release["sha256"]).to_lowercase()).collect())
}

/// What the hub tells about the mod `id`, nothing when it does not have it.
fn about(hub: &str, id: &str) -> Result<Value, String> {
    let (owner, name) = id.split_once('/').unwrap_or_default();
    let url = format!("{hub}/mods/{}/{}", http::quote(owner), http::quote(name));
    let answer = http::send(http::get(&url).timeout(Duration::from_secs(30)));
    Ok(read(answer)?.unwrap_or_default())
}

/// The id and the hub's own SHA-256 of each file in `hashes` that the hub has.
fn known(hub: &str, hashes: &[String]) -> Result<HashMap<String, (String, String)>, String> {
    let mut known = HashMap::new();
    for some in hashes.chunks(HASHES) {
        let ask = http::post(&format!("{hub}/mods/lookup")).timeout(Duration::from_secs(30));
        let body = json!({ "hashes": some, "include_releases": true, "releases": "latest" });
        let answer = read(http::send_json(ask, &body))?.unwrap_or_default();
        for (hash, found) in answer["results"].as_object().into_iter().flatten() {
            let (owner, name) = (text(&found["mod"]["handle"]), text(&found["mod"]["slug"]));
            let id = format!("{owner}/{name}");
            let sha256 = text(&found["release"]["sha256"]).to_lowercase();
            if is_id(&id) && version(&sha256).is_some() {
                known.insert(hash.to_lowercase(), (id, sha256));
            }
        }
    }
    Ok(known)
}

/// The mods in the game with their files' hashes.
fn hashed(mine: Vec<Mine>) -> Result<Vec<(Mine, String)>, String> {
    let hash = |one: Mine| {
        let hash = files::hash_of(Path::new(&one.path));
        let hash = hash.map_err(|error| t!("share.cannot_be_read", name = one.name, error))?;
        Ok((one, hash))
    };
    mine.into_iter().map(hash).collect()
}

/// A code, and the names of the mods that are not in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    code: Option<String>,
    count: usize,
    not: Vec<String>,
}

fn make(hub: &str, mine: Vec<Mine>) -> Result<Made, String> {
    let mine = hashed(mine)?;
    let hashes: Vec<String> = mine.iter().map(|(_, hash)| hash.clone()).collect();
    let known = known(hub, &hashes)?;
    let (mut named, mut not) = (Vec::new(), Vec::new());
    for (one, hash) in mine {
        match known.get(&hash).and_then(|(id, sha256)| Some((id, version(sha256)?))) {
            Some((id, version)) => named.push(Named { id: id.clone(), version }),
            None => not.push(one.name),
        }
    }
    if named.len() > MOST {
        return Err(t!("share.a_code_holds_mods_turn_some", most = MOST));
    }
    let code = (!named.is_empty()).then(|| encode(&named));
    Ok(Made { code, count: named.len(), not })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// The same version is in the game.
    Here,
    Get,
    /// Another version is in the game, and goes.
    Swap,
    /// Another version is in the game, and stays.
    Locked,
    /// The hub does not have it any more.
    Gone,
}

/// A mod of a code.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Want {
    id: String,
    title: String,
    author: String,
    tag: String,
    size: u64,
    sha256: String,
    url: String,
    zip: bool,
    /// The mod's file in the game now.
    old: Option<PathBuf>,
    state: State,
}

/// What a code would bring.
#[derive(Debug, Clone)]
pub struct Plan {
    wants: Vec<Want>,
}

impl Plan {
    fn to_get(&self) -> impl Iterator<Item = &Want> {
        self.wants.iter().filter(|want| matches!(want.state, State::Get | State::Swap))
    }
}

fn look(hub: &str, code: &str, mine: Vec<Mine>) -> Result<Plan, String> {
    let named = decode(code)?;
    let mine = hashed(mine)?;
    let hashes: Vec<String> = mine.iter().map(|(_, hash)| hash.clone()).collect();
    plan(hub, named, &mine, &known(hub, &hashes)?)
}

fn plan(
    hub: &str,
    named: Vec<Named>,
    mine: &[(Mine, String)],
    known: &HashMap<String, (String, String)>,
) -> Result<Plan, String> {
    let mut wants = Vec::new();
    for one in named {
        let mut want = found(&one, &about(hub, &one.id)?);
        let ours = mine.iter().filter_map(|(entry, hash)| {
            known.get(hash).filter(|(id, _)| *id == one.id).map(|(_, sha256)| (entry, sha256))
        });
        // The same version first, should there be two.
        if let Some((entry, sha256)) = ours.max_by_key(|(_, sha256)| **sha256 == want.sha256) {
            want.old = Some(PathBuf::from(&entry.path));
            want.state = match want.state {
                _ if version(sha256) == Some(one.version) => State::Here,
                State::Get if entry.locked => State::Locked,
                State::Get => State::Swap,
                state => state,
            };
        }
        wants.push(want);
    }
    Ok(Plan { wants })
}

/// The version that `named` names, in what the hub tells `about` the mod.
fn found(named: &Named, about: &Value) -> Want {
    let title = Some(text(&about["title"])).filter(|title| !title.is_empty());
    let mut want = Want {
        id: named.id.clone(),
        title: look::short(&title.unwrap_or_else(|| named.id.clone()), 60),
        author: look::short(&text(&about["author"]), 40),
        tag: String::new(),
        size: 0,
        sha256: String::new(),
        url: String::new(),
        zip: false,
        old: None,
        state: State::Gone,
    };
    let releases = about["releases"].as_array().map(Vec::as_slice).unwrap_or_default();
    let this = releases
        .iter()
        .find(|release| version(&text(&release["sha256"]).to_lowercase()) == Some(named.version));
    let Some(this) = this else { return want };
    let (url, size) = (text(&this["download_url"]), this["size"].as_u64().unwrap_or(MOD_MAX));
    want.tag = look::short(&text(&this["tag"]), 20);
    want.sha256 = text(&this["sha256"]).to_lowercase();
    want.zip = text(&this["format"]).trim_start_matches('.').eq_ignore_ascii_case("zip")
        || text(&this["filename"]).to_lowercase().ends_with(".zip");
    if server::secure(&url).is_ok() && size < MOD_MAX {
        want.state = State::Get;
    }
    (want.url, want.size) = (url, size);
    want
}

/// Gets the mod and puts it in the game in `folder`; returns its file's name.
fn fetch(folder: &Path, want: &Want) -> Result<String, String> {
    let ask = http::get(&want.url).timeout(Duration::from_secs(600));
    let answer = http::send(ask).map_err(|error| error.to_string())?;
    if answer.status() != 200 {
        return Err(t!("share.the_mods_hub_answered", status = answer.status()));
    }
    let bytes = http::read_bytes(answer, want.size + 1).map_err(|error| error.to_string())?;
    if files::hex(&Sha256::digest(&bytes)) != want.sha256 {
        return Err(t!("share.it_did_not_arrive_as_the").into());
    }
    let name = file_name(want, &bytes)?;
    let mods = folder.join("mods");
    if let Some(there) = assign::held(&mods, &name)
        && want.old.as_ref().is_none_or(|old| !same(old, &there))
    {
        return Err(t!("share.another_mod_in_the_game_has", name));
    }
    let new = folder.join(files::OWN).join(format!("{}.part", want.sha256));
    let kept = new.parent().map_or(Ok(()), std::fs::create_dir_all);
    kept.and_then(|()| std::fs::write(&new, &bytes))
        .map_err(|error: io::Error| error.to_string())?;
    let done = assign::put(&new, &mods, &name);
    let _ = std::fs::remove_file(new);
    done?;
    if let Some(old) =
        want.old.as_ref().filter(|old| old.is_file() && !same(old, &mods.join(&name)))
    {
        mods::remove(folder, old)?;
    }
    Ok(name)
}

fn same(a: &Path, b: &Path) -> bool {
    let whole = |path: &Path| std::fs::canonicalize(path).ok();
    whole(a).is_some_and(|a| whole(b) == Some(a))
}

/// The name for the mod's file. The game wants a `.tmod` to be named after its own title.
fn file_name(want: &Want, bytes: &[u8]) -> Result<String, String> {
    let title = if want.zip {
        Some(want.title.clone())
    } else {
        let read = TroveMod::read_tmod(Path::new("new.tmod"), bytes.to_vec(), true);
        let read = read.map_err(|error| t!("share.it_is_not_a_mod", error))?;
        read.name().map(str::to_owned)
    };
    let mut name = title.unwrap_or_else(|| want.title.clone());
    name.retain(|c| !c.is_control() && !r#"<>:"/\|?*"#.contains(c));
    let name = name.trim().trim_end_matches('.');
    let name = format!("{name}.{}", if want.zip { "zip" } else { "tmod" });
    if files::inside(&name) && !name.starts_with('.') {
        Ok(name)
    } else {
        Err(t!("share.its_name_does_not_fit_a", name))
    }
}

/// Gets what the player does not have, turns on the mods of the code and, with `others`, turns off
/// every other.
fn get(folder: &Path, plan: &Plan, others: bool, rules: &[Rule]) -> Result<Option<String>, String> {
    let (mut names, mut failed) = (Vec::new(), Vec::new());
    for want in &plan.wants {
        match (want.state, &want.old) {
            (State::Get | State::Swap, _) => match fetch(folder, want) {
                Ok(name) => names.push(name),
                Err(why) => {
                    failed.push(t!("share.was_not_added", title = want.title, why));
                    names.extend(want.old.as_deref().and_then(assign::name));
                }
            },
            (_, Some(old)) => names.extend(assign::name(old)),
            (_, None) => {}
        }
    }
    let wanted = |one: &Mine| {
        assign::name(Path::new(&one.path))
            .is_some_and(|name| names.iter().any(|one| one.eq_ignore_ascii_case(&name)))
    };
    let (on, off): (Vec<Mine>, Vec<Mine>) = mods::mine(folder)?.into_iter().partition(wanted);
    let paths = |some: Vec<Mine>, on: bool| -> Vec<String> {
        some.into_iter().filter(|one| one.on != on).map(|one| one.path).collect()
    };
    if others {
        mods::turn(folder, &paths(off, false), false)?;
    }
    let on: Vec<Mine> = on.into_iter().filter(|one| !one.on || !rules.is_empty()).collect();
    let files: Vec<PathBuf> = on.iter().map(|one| PathBuf::from(&one.path)).collect();
    let (broken, _) = rules::broken(rules, &files);
    let (bad, good) = on
        .into_iter()
        .partition(|one| broken.iter().any(|broken| broken.file == Path::new(&one.path)));
    mods::turn(folder, &paths(bad, false), false)?;
    mods::turn(folder, &paths(good, true), true)?;
    failed.extend(
        broken.iter().map(|one| t!("share.is_not_allowed_on_this_server", name = one.name)),
    );
    if !failed.is_empty() {
        return Err(failed.join(" "));
    }
    let count = plan.to_get().count();
    Ok(Some(many!(count, "share.added", count)))
}

#[derive(Clone)]
pub enum Message {
    Open,
    Close,
    Make,
    Made(u64, Result<Made, String>),
    Copy,
    Typed(String),
    Look,
    Looked(u64, Result<Plan, String>),
    Others(bool),
    Get,
}

/// The page that is over the list of mods.
#[derive(Default)]
pub struct Share {
    made: Option<Made>,
    copied: bool,
    typed: String,
    plan: Option<Plan>,
    others: bool,
    pub working: bool,
    /// Grows with each question, so that a late answer to an earlier one is dropped.
    asked: u64,
}

#[cfg(test)]
impl Share {
    pub fn looks_up(&self, code: &str) -> bool {
        self.working && self.typed == code && self.plan.is_none()
    }
}

fn say(message: Message) -> app::Message {
    app::Message::Mods(mods::Message::Share(message))
}

pub fn update(mods: &mut Mods, message: Message) -> Task<app::Message> {
    match message {
        Message::Open => {
            let asked = mods.share.take().map_or(0, |share| share.asked) + 1;
            mods.share = Some(Share { asked, ..Share::default() });
            mods.trouble = None;
            return Task::none();
        }
        Message::Close => {
            mods.trouble = None;
            if let Some(share) = &mut mods.share
                && share.plan.take().is_some()
            {
                return Task::none();
            }
            mods.share = None;
            return Task::none();
        }
        _ => {}
    }
    let folder = mods.folder().to_owned();
    let mine: Vec<Mine> = mods.mine.iter().flatten().filter(|one| !one.workshop).cloned().collect();
    let steam: Vec<String> = mods
        .mine
        .iter()
        .flatten()
        .filter(|one| one.workshop && one.on)
        .map(|one| one.name.clone())
        .collect();
    let Some(share) = &mut mods.share else { return Task::none() };
    let ask = |share: &mut Share| {
        share.asked += 1;
        share.working = true;
        share.asked
    };
    match message {
        Message::Open | Message::Close => {}
        Message::Make if !share.working => {
            let asked = ask(share);
            mods.trouble = None;
            return work(move || {
                let on = mine.into_iter().filter(|one| one.on).collect();
                let made = make(btt_core::KIWI_API_BASE, on).map(|mut made| {
                    made.not.extend(steam);
                    made
                });
                say(Message::Made(asked, made))
            });
        }
        Message::Made(asked, made) if asked == share.asked => {
            share.working = false;
            share.copied = false;
            match made {
                Ok(made) => share.made = Some(made),
                Err(why) => mods.trouble = Some(why),
            }
        }
        Message::Copy => {
            if let Some(code) = share.made.as_ref().and_then(|made| made.code.clone()) {
                share.copied = true;
                return iced::clipboard::write(code);
            }
        }
        Message::Typed(typed) => share.typed = typed,
        Message::Look if !share.working => {
            let (asked, code) = (ask(share), share.typed.clone());
            mods.trouble = None;
            return work(move || {
                // Read again: the list may not be there yet when a link asks.
                let mine = mods::mine(&folder).map(|mut mine| {
                    mine.retain(|one| !one.workshop);
                    mine
                });
                let plan = mine.and_then(|mine| look(HUB, &code, mine));
                say(Message::Looked(asked, plan))
            });
        }
        Message::Looked(asked, plan) if asked == share.asked => {
            share.working = false;
            match plan {
                Ok(plan) => share.plan = Some(plan),
                Err(why) => mods.trouble = Some(why),
            }
        }
        Message::Others(others) => share.others = others,
        Message::Get => {
            if !mods.doing.is_empty() {
                return Task::none();
            }
            let (others, rules) = (share.others, Arc::clone(&mods.rules));
            let Some(plan) = share.plan.take() else { return Task::none() };
            mods.share = None;
            mods.listing = None;
            let done = mods.change_all(move |_| get(&folder, &plan, others, &rules));
            mods.said = Some(t!("share.getting_the_mods_of_the_code").into());
            return done;
        }
        _ => {}
    }
    Task::none()
}

pub fn view<'a>(mods: &'a Mods, share: &'a Share) -> Part<'a> {
    let trouble = mods.trouble.as_ref().map(|why| words(why.as_str(), 14.0, look::BAD));
    if let Some(plan) = &share.plan {
        return planned(mods, share, plan);
    }
    let any = mods.mine.iter().flatten().any(|one| one.on);
    let make = (any && !share.working).then(|| say(Message::Make));
    let mut ours = column![
        strong(t!("share.share_your_mods"), 18.0),
        words(t!("share.asks_the_mods_hub_which_of"), 14.0, look::INK_2,),
    ]
    .spacing(10);
    if let Some(made) = &share.made {
        if let Some(code) = &made.code {
            let shown: String = code.chars().take(60).collect();
            let shown = if shown.len() < code.len() { format!("{shown}...") } else { shown };
            let copy = if share.copied { t!("share.copied") } else { t!("share.copy_the_code") };
            ours = ours
                .push(words(
                    many!(made.count, "share.a_code_for", count = made.count),
                    14.0,
                    look::INK,
                ))
                .push(words(shown, 13.0, look::INK_2))
                .push(plain(copy, Some(say(Message::Copy))));
        } else {
            ours = ours.push(words(t!("share.the_mods_hub_has_none_of"), 14.0, look::INK));
        }
        if !made.not.is_empty() {
            let not = t!("share.not_shared_as_they_are_not", not = made.not.join(", "));
            ours = ours.push(words(not, 14.0, look::MARK));
        }
    } else {
        let label =
            if share.working { t!("share.asking_the_mods_hub") } else { t!("share.make_a_code") };
        ours = ours.push(steady(label, make));
    }
    let look = (!share.working && !share.typed.trim().is_empty()).then(|| say(Message::Look));
    let field = text_input(t!("share.paste_a_code_here"), &share.typed)
        .id("code")
        .on_input(|typed| say(Message::Typed(typed)))
        .on_submit_maybe(look.clone())
        .padding([8, 12])
        .size(15)
        .style(look::field)
        .font(look::font())
        .width(Length::Fill);
    let theirs = column![
        strong(t!("share.use_a_code"), 18.0),
        words(t!("share.shows_its_mods_first_nothing_is"), 14.0, look::INK_2),
        row![field, steady(t!("share.show_its_mods"), look)].spacing(10),
    ]
    .spacing(10);
    let whole =
        column![ours, theirs].push(trouble).push(link(t!("share.back"), say(Message::Close)));
    let whole = container(whole.spacing(26).max_width(620)).center_x(Length::Fill);
    scrollable(whole.padding([8, 16])).style(look::scroll).height(Length::Fill).into()
}

fn planned<'a>(mods: &'a Mods, share: &'a Share, plan: &'a Plan) -> Part<'a> {
    let rows = plan.wants.iter().map(|want| {
        let (said, colour) = match want.state {
            State::Here => (t!("share.in_the_game").to_owned(), look::INK_2),
            State::Get => (look::size(want.size), look::INK),
            State::Swap => (t!("share.instead_of_yours", size = look::size(want.size)), look::INK),
            State::Locked => (t!("share.yours_is_locked_and_stays").to_owned(), look::MARK),
            State::Gone => (t!("share.not_on_the_mods_hub_any").to_owned(), look::BAD),
        };
        let by = [want.author.as_str(), want.tag.as_str()];
        let by = by.into_iter().filter(|one| !one.is_empty()).collect::<Vec<_>>().join(", ");
        let about = column![strong(want.title.as_str(), 15.0), words(by, 13.0, look::INK_2)];
        let line = row![about.width(Length::Fill), words(said, 14.0, colour)];
        container(line.spacing(16).align_y(Alignment::Center))
            .padding([8, 14])
            .width(Length::Fill)
            .style(look::card)
            .into()
    });
    let rows = Column::with_children(rows).spacing(6).padding(iced::Padding::ZERO.right(16));
    let rows = scrollable(rows).style(look::scroll).width(Length::Fill).height(Length::Fill);
    let (count, size) =
        plan.to_get().fold((0, 0), |(count, size), one| (count + 1, size + one.size));
    let label = match count {
        0 => t!("share.turn_them_on").to_owned(),
        _ => many!(count, "share.get", count, size = look::size(size)),
    };
    let some = plan.wants.iter().any(|want| want.state != State::Gone);
    let get = (some && mods.doing.is_empty()).then(|| say(Message::Get));
    let get = iced::widget::button(look::label(label).size(15))
        .padding([8, 16])
        .style(look::plain_button)
        .on_press_maybe(get);
    let others = checkbox(share.others)
        .label(t!("share.turn_my_other_mods_off"))
        .on_toggle(|on| say(Message::Others(on)))
        .size(18)
        .text_size(15)
        .style(look::check)
        .font(look::font());
    let buttons =
        row![reach(get, true), reach(others, true), link(t!("share.back"), say(Message::Close))];
    let count = plan.wants.len();
    let title = many!(count, "share.the_mods_of_this_code", count);
    let whole = column![strong(title, 18.0), rows, buttons.spacing(18).align_y(Alignment::Center),];
    center(whole.spacing(12).max_width(760)).into()
}

#[cfg(test)]
pub mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    use super::*;
    use crate::mods::tests::one;

    fn hash(body: &[u8]) -> String {
        files::hex(&Sha256::digest(body))
    }

    fn mod_file(title: &str) -> Vec<u8> {
        btt_core::modfile::format::write_container(1, &[("title", title)], &[]).unwrap()
    }

    /// A hub with these mods: the id's second part, and the file.
    fn hub(mods: Vec<(&'static str, Vec<u8>)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let own = base.clone();
        std::thread::spawn(move || {
            let release = |name: &str, file: &[u8]| {
                json!({ "tag": "v1", "format": "tmod", "sha256": hash(file), "size": file.len(),
                    "filename": "x.tmod", "download_url": format!("{own}/file/{name}") })
            };
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut from = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                from.read_line(&mut first).unwrap();
                let mut size = 0;
                loop {
                    let mut line = String::new();
                    from.read_line(&mut line).unwrap();
                    let line = line.trim().to_lowercase();
                    if let Some(long) = line.strip_prefix("content-length:") {
                        size = long.trim().parse().unwrap();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                let mut asked = vec![0; size];
                from.read_exact(&mut asked).unwrap();
                let path = first.split(' ').nth(1).unwrap();
                let found = mods.iter().find(|(name, _)| path.ends_with(&format!("/{name}")));
                let body = if path == "/mods/lookup" {
                    let asked: Value = serde_json::from_slice(&asked).unwrap();
                    let asked = asked["hashes"].as_array().unwrap();
                    let mut results = json!({});
                    for (name, file) in &mods {
                        if asked.contains(&json!(hash(file))) {
                            results[hash(file)] = json!({ "release": release(name, file),
                                "mod": { "handle": "amy", "slug": name } });
                        }
                    }
                    json!({ "results": results }).to_string().into_bytes()
                } else if path.starts_with("/file/") {
                    found.unwrap().1.clone()
                } else if let Some((name, file)) = found {
                    json!({ "title": name, "author": "Amy", "releases": [release(name, file)] })
                        .to_string()
                        .into_bytes()
                } else {
                    Vec::new()
                };
                let status = if body.is_empty() { "404 No" } else { "200 OK" };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(&[head.as_bytes(), &body].concat()).unwrap();
            }
        });
        base
    }

    fn named(id: &str) -> Named {
        Named { id: id.into(), version: [7; VERSION] }
    }

    /// A code of the mods with these ids, and the link that has it.
    pub fn linked(ids: &[&str]) -> (String, String) {
        let code = encode(&ids.iter().map(|id| named(id)).collect::<Vec<_>>());
        let link = format!("libretrv:mods/{}", for_link(&code));
        (code, link)
    }

    #[test]
    fn a_code_reads_back_as_it_was() {
        let mods = [named("amy/hat"), named("Bob/red-cap_2")];
        let code = encode(&mods);
        assert_eq!(decode(&code).as_deref(), Ok(&mods[..]));
        let (start, end) = code.split_at(20);
        assert_eq!(decode(&format!(" `{start}\r\n{end}` ")).as_deref(), Ok(&mods[..]));
        for bad in ["", "hello", START, &code[..code.len() - 4], &code.replace("Fte", "Ftd")] {
            assert!(decode(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_code_names_nothing_but_mods() {
        for id in ["amy", "../hat", "amy/..", "amy/a/b", "/hat", "amy/", "amy/a\\b", "amy/a\n"] {
            assert!(decode(&encode(&[named(id)])).is_err(), "{id}");
        }
        assert!(decode(&encode(&[])).is_err());
        assert!(decode(&encode(&vec![named("a/b"); MOST])).is_ok());
        assert!(decode(&encode(&vec![named("a/b"); MOST + 1])).is_err());
    }

    #[test]
    fn a_code_is_seen_before_anything_is_added() {
        use crate::app::tests::{press, ready};
        use crate::mods_view::tests::draw;

        let own = tempfile::tempdir().unwrap();
        let mut launcher = ready(own.path());
        launcher.mods_open = true;
        launcher.mods.mine = Some(vec![one("Hat", "amy", &[])]);
        press(&mut launcher, "Share", "share-before");
        draw(&mut launcher, "share");
        let code = encode(&vec![named("amy/hat"); 3]);
        let not = vec!["My own hat".to_owned(), "Blue Dragon".to_owned()];
        let tell = |launcher: &mut app::Launcher, message| {
            let _ = launcher.update(say(message));
        };
        let made = Made { code: Some(code.clone()), count: 3, not };
        tell(&mut launcher, Message::Made(9, Ok(made.clone())));
        assert!(launcher.mods.share.as_ref().unwrap().made.is_none(), "an answer to nothing");
        tell(&mut launcher, Message::Made(1, Ok(made)));
        tell(&mut launcher, Message::Typed(code));
        draw(&mut launcher, "share-made");
        let want = |title: &str, state| Want {
            title: title.into(),
            author: "amy".into(),
            tag: "v1.2".into(),
            size: 3_400_000,
            state,
            ..found(&named("amy/hat"), &Value::Null)
        };
        let wants = vec![
            want("Red Hat", State::Here),
            want("Crystal Wings", State::Get),
            want("Better Health Bars", State::Swap),
            want("Dragon", State::Locked),
            want("amy/old", State::Gone),
        ];
        let plan = || Plan { wants: wants.clone() };
        tell(&mut launcher, Message::Looked(1, Ok(plan())));
        draw(&mut launcher, "share-plan");
        let label = format!("Get 2 mods, {}", look::size(6_800_000));
        press(&mut launcher, "Back", "share-wide");
        assert!(launcher.mods.share.is_some() && launcher.mods.doing.is_empty());
        tell(&mut launcher, Message::Looked(1, Ok(plan())));
        let _ = launcher.mods.share.as_ref().map(|share| assert!(share.plan.is_some()));
        assert!(view_has(&launcher, &label));
    }

    fn view_has(launcher: &app::Launcher, words: &str) -> bool {
        let mut window = iced_test::simulator(crate::view::view(launcher));
        window.find(words).is_ok()
    }

    #[test]
    fn a_friend_gets_the_mods_of_a_code() {
        let dir = tempfile::tempdir().unwrap();
        let (hat, cap) = (mod_file("Red: Hat"), mod_file("Cap"));
        let hub = hub(vec![("hat", hat.clone()), ("cap", cap.clone())]);
        let file = |name: &str, body: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, body).unwrap();
            Mine { path: path.display().to_string(), ..one(name, "", &[]) }
        };
        let mine =
            || vec![file("Hat.tmod", &hat), file("Cap.tmod", &cap), file("Local.tmod", b"mine")];
        let made = make(&hub, mine()).unwrap();
        assert_eq!((made.count, made.not.as_slice()), (2, &["Local.tmod".to_owned()][..]));
        let code = made.code.unwrap();

        let states = |plan: &Plan| plan.wants.iter().map(|want| want.state).collect::<Vec<_>>();
        assert_eq!(states(&look(&hub, &code, mine()).unwrap()), [State::Here, State::Here]);
        let plan = look(&hub, &code, Vec::new()).unwrap();
        assert_eq!(states(&plan), [State::Get, State::Get]);

        let game = dir.path().join("Game");
        assert_eq!(fetch(&game, &plan.wants[0]), Ok("Red Hat.tmod".into()), "a safe name");
        assert_eq!(std::fs::read(game.join("mods/Red Hat.tmod")).unwrap(), hat);

        // A file of the player's own with that name stays.
        std::fs::write(game.join("mods/Cap.tmod.disabled"), "mine").unwrap();
        assert!(fetch(&game, &plan.wants[1]).unwrap_err().contains("another mod"));
        assert!(!game.join("mods/Cap.tmod").exists());
        let other = Want { sha256: hash(&cap), ..plan.wants[0].clone() };
        assert!(fetch(&game, &other).unwrap_err().contains("did not arrive"));
        assert!(std::fs::read_dir(game.join(files::OWN)).unwrap().next().is_none());

        let gone = encode(&[named("amy/hat"), named("amy/none")]);
        let gone = look(&hub, &gone, Vec::new()).unwrap();
        assert_eq!(states(&gone), [State::Gone, State::Gone], "never another version");
        assert_eq!(gone.to_get().count(), 0);
    }

    #[test]
    fn another_version_is_swapped_unless_it_is_locked() {
        let dir = tempfile::tempdir().unwrap();
        let (new, old) = (mod_file("Hat"), mod_file("Hat (old)"));
        // The hub tells two files of one mod apart by their hash.
        let base = hub(vec![("hat", new.clone())]);
        let path = dir.path().join("Hat.tmod");
        std::fs::write(&path, &old).unwrap();
        let mine = |locked| {
            let path = path.display().to_string();
            let known = HashMap::from([(hash(&old), ("amy/hat".to_owned(), hash(&old)))]);
            (vec![(Mine { path, locked, ..one("Hat", "", &[]) }, hash(&old))], known)
        };
        let code = Named { id: "amy/hat".into(), version: version(&hash(&new)).unwrap() };
        for (locked, state) in [(false, State::Swap), (true, State::Locked)] {
            let (mine, known) = mine(locked);
            let plan = plan(&base, vec![code.clone()], &mine, &known).unwrap();
            assert_eq!(plan.wants[0].state, state);
            assert_eq!(plan.wants[0].old.as_deref(), Some(path.as_path()));
        }
    }

    /// Goes to the real hub, with `APPDATA` set to a throwaway folder.
    #[test]
    #[ignore = "needs the network"]
    fn a_code_works_with_the_real_hub() {
        let hub = btt_core::KIWI_API_BASE;
        let dir = tempfile::tempdir().unwrap();
        let mods = dir.path().join("mods");
        std::fs::create_dir(&mods).unwrap();
        std::fs::write(mods.join("Mine.tmod"), mod_file("Mine")).unwrap();
        let list = read(http::send(http::get(&format!("{hub}/mods?limit=2")))).unwrap().unwrap();
        let named = list["items"].as_array().unwrap().iter().map(|one| {
            let id = format!("{}/{}", text(&one["handle"]), text(&one["slug"]));
            let about = read(http::send(http::get(&format!("{hub}/mods/{id}")))).unwrap().unwrap();
            let sha256 = text(&about["releases"][0]["sha256"]);
            Named { id, version: version(&sha256).unwrap() }
        });
        let code = encode(&named.collect::<Vec<_>>());
        let plan = look(hub, &code, mods::mine(dir.path()).unwrap()).unwrap();
        assert_eq!(plan.to_get().count(), 2);
        println!("{:?}", get(dir.path(), &plan, true, &[]).unwrap());
        let now = mods::mine(dir.path()).unwrap();
        assert_eq!(now.iter().filter(|one| one.on).count(), 2, "Mine is off");
        let made = make(hub, now).unwrap();
        assert_eq!((made.count, made.not), (2, vec!["Mine".to_owned()]));
        assert_eq!(decode(&made.code.unwrap()).unwrap().len(), 2);
    }
}
