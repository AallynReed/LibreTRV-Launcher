//! The Home tab: what the server's public API says is going on. Only a server that names its API
//! has the tab, and a part that is off there is left out here. Nothing about the player is sent.

use std::time::{Duration, Instant};

use iced::widget::{Column, button, column, container, row, scrollable};
use iced::{Alignment, Length, Task};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use ureq::Agent;

use crate::app::{self, Launcher, work};
use crate::keys::reach;
use crate::look::{self, strong, words};
use crate::server;
use crate::view::{Part, steady, tab};

const ANSWER_MAX: u64 = 1024 * 1024;

/// The server's answers may be as old, so asking sooner says nothing new.
const FRESH: Duration = Duration::from_secs(60);

/// The list, which the arrow keys scroll.
pub const LIST: &str = "home";

/// The longest text of the server's that is shown whole.
const LONGEST: usize = 300;

#[derive(Debug, Clone, Deserialize)]
struct Status {
    players_online: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Events {
    items: Vec<Event>,
}

#[derive(Debug, Clone, Deserialize)]
struct Event {
    kind: String,
    name: Option<String>,
    description: Option<String>,
    on: bool,
    starts_at: Option<String>,
    ends_at: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Winners {
    contests: Vec<Contest>,
}

#[derive(Debug, Clone, Deserialize)]
struct Contest {
    name: String,
    ended_at: Option<String>,
    first: Vec<Winner>,
}

#[derive(Debug, Clone, Deserialize)]
struct Winner {
    rank: u32,
    name: String,
}

/// What the parts of the API said; none of one that is off or did not answer.
#[derive(Debug, Clone, Default)]
pub struct Said {
    status: Option<Status>,
    events: Option<Events>,
    winners: Option<Winners>,
    pub trouble: Option<String>,
}

#[derive(Default)]
pub struct Home {
    pub open: bool,
    /// The API that is asked, or was last.
    api: Option<String>,
    asked: Option<Instant>,
    asking: bool,
    said: Option<Said>,
}

#[derive(Clone)]
pub enum Message {
    Show,
    Again,
    /// What the API at this address said.
    Said(String, Said),
}

fn send(message: Message) -> app::Message {
    app::Message::Home(message)
}

fn part<T: DeserializeOwned>(agent: &Agent, api: &str, path: &str) -> Result<Option<T>, String> {
    let url = format!("{}/api/v1/{path}", api.trim_end_matches('/'));
    let Some(bytes) = server::found(agent, &url, ANSWER_MAX)? else { return Ok(None) };
    let read = serde_json::from_slice(&bytes);
    read.map(Some).map_err(|_| t!("server.the_address_answered_but_not_as").to_owned())
}

fn ask(agent: &Agent, api: &str) -> Said {
    let mut trouble = None;
    let status = kept(part(agent, api, "status"), &mut trouble);
    // The others would only wait as long for a server that is not there.
    if trouble.is_some() {
        return Said { trouble, ..Said::default() };
    }
    let events = kept(part(agent, api, "events?days=30&per_page=100"), &mut trouble);
    let winners = kept(part(agent, api, "winners"), &mut trouble);
    Said { status, events, winners, trouble }
}

fn kept<T>(answer: Result<Option<T>, String>, trouble: &mut Option<String>) -> Option<T> {
    answer.unwrap_or_else(|why| {
        trouble.get_or_insert(why);
        None
    })
}

impl Home {
    /// Asks `api` again once its last answer is old, or at once when the player wants it.
    pub fn look(&mut self, agent: &Agent, api: &str, now: bool) -> Task<app::Message> {
        if self.api.as_deref() != Some(api) {
            *self = Self { open: self.open, api: Some(api.to_owned()), ..Self::default() };
        }
        let fresh = self.asked.is_some_and(|asked| asked.elapsed() < FRESH);
        if self.asking || (fresh && !now) {
            return Task::none();
        }
        (self.asking, self.asked) = (true, Some(Instant::now()));
        let (agent, api) = (agent.clone(), api.to_owned());
        work(move || {
            let said = ask(&agent, &api);
            send(Message::Said(api, said))
        })
    }

    pub fn said(&mut self, api: &str, said: Said) {
        if self.api.as_deref() == Some(api) {
            (self.asking, self.said) = (false, Some(said));
        }
    }
}

impl Events {
    fn named(&self) -> impl Iterator<Item = (&Event, &str)> {
        self.items.iter().filter_map(|event| Some((event, event.name.as_deref()?)))
    }

    fn on(&self, kinds: &[&str]) -> Vec<(&Event, &str)> {
        let on = |(event, _): &(&Event, &str)| event.on && kinds.contains(&event.kind.as_str());
        self.named().filter(on).collect()
    }

    /// The season or event that starts first of those to come.
    fn next(&self) -> Option<(&Event, &str)> {
        let to_come = self.named().filter(|(event, _)| !event.on && is_event(event));
        let timed = to_come.filter_map(|one| Some((moment(one.0.starts_at.as_deref()?)?, one)));
        timed.min_by_key(|(at, _)| *at).map(|(_, one)| one)
    }
}

const EVENTS: [&str; 2] = ["season", "event"];

fn is_event(event: &Event) -> bool {
    EVENTS.contains(&event.kind.as_str())
}

fn moment(at: &str) -> Option<chrono::DateTime<chrono::Local>> {
    let at = chrono::DateTime::parse_from_rfc3339(at).ok()?;
    Some(at.with_timezone(&chrono::Local))
}

/// `at` as the player's clock has it.
fn date(at: Option<&String>) -> Option<String> {
    Some(moment(at?)?.format(t!("account_view.date")).to_string())
}

/// The tab, for a server that names its API or has news.
pub fn heading(app: &Launcher) -> Option<Part<'_>> {
    app.has_home().then(|| tab(t!("home.home"), app.at_home(), send(Message::Show)))
}

fn block<'a>(title: &'a str, inside: Vec<Part<'a>>) -> Part<'a> {
    let inside = Column::with_children(inside).spacing(8);
    container(column![strong(title, 16.0), inside].spacing(8))
        .padding([12, 16])
        .width(Length::Fill)
        .style(look::card)
        .into()
}

fn event<'a>((event, name): (&'a Event, &'a str), when: Option<String>) -> Part<'a> {
    let about = event.description.as_deref().filter(|about| !about.trim().is_empty());
    let about = about.map(|about| words(look::short(about, LONGEST), 14.0, look::INK_2));
    let when = when.map(|when| words(when, 13.0, look::INK_2));
    let name = strong(look::short(name, LONGEST), 15.0);
    column![name].push(about).push(when).spacing(3).into()
}

/// A post, whose title opens its page.
fn post(post: &server::Post) -> Part<'_> {
    let kind = (post.kind == "patch_notes").then(|| t!("home.patch_notes").to_owned());
    let about: Vec<String> = kind.into_iter().chain(date(post.posted_at.as_ref())).collect();
    let about = (!about.is_empty()).then(|| words(about.join(", "), 13.0, look::INK_2));
    let title = reach(
        button(look::label(look::short(&post.title, LONGEST)).size(15))
            .padding(0)
            .style(look::link)
            .on_press(app::Message::Open(post.url.clone())),
        true,
    );
    column![title].push(about).spacing(3).into()
}

fn contest(contest: &Contest) -> Part<'_> {
    let first = contest.first.iter().map(|one| format!("{}. {}", one.rank, one.name));
    let first = look::short(&first.collect::<Vec<_>>().join(", "), LONGEST);
    let ended = date(contest.ended_at.as_ref()).map(|at| t!("home.ended", at));
    column![strong(look::short(&contest.name, LONGEST), 15.0), words(first, 14.0, look::INK)]
        .push(ended.map(|ended| words(ended, 13.0, look::INK_2)))
        .spacing(3)
        .into()
}

pub fn view(app: &Launcher) -> Part<'_> {
    let home = &app.home;
    let mut blocks: Vec<Part> = Vec::new();
    let notice = app.info.as_ref().and_then(|info| info.notice.as_deref());
    let notice = notice.filter(|notice| !notice.trim().is_empty());
    let posts = app.info.iter().flat_map(|info| &info.news).map(post);
    let news = notice.map(|notice| words(notice, 15.0, look::INK).into());
    let news: Vec<Part> = news.into_iter().chain(posts).collect();
    if !news.is_empty() {
        blocks.push(block(t!("home.news"), news));
    }
    let said = home.said.as_ref();
    if let Some(events) = said.and_then(|said| said.events.as_ref()) {
        let ends = |one: (_, _)| {
            let (about, _): (&Event, &str) = one;
            event(one, date(about.ends_at.as_ref()).map(|at| t!("home.ends", at)))
        };
        for (title, kinds) in
            [(t!("home.todays_bonus"), &["bonus"][..]), (t!("home.on_now"), &EVENTS)]
        {
            let on: Vec<Part> = events.on(kinds).into_iter().map(ends).collect();
            if !on.is_empty() {
                blocks.push(block(title, on));
            }
        }
        if let Some(next) = events.next() {
            let starts = date(next.0.starts_at.as_ref()).map(|at| t!("home.starts", at));
            blocks.push(block(t!("home.next_event"), vec![event(next, starts)]));
        }
    }
    if let Some(winners) = said.and_then(|said| said.winners.as_ref()) {
        let won = winners.contests.iter().filter(|contest| !contest.first.is_empty());
        let won: Vec<Part> = won.map(contest).collect();
        if !won.is_empty() {
            blocks.push(block(t!("home.contest_winners"), won));
        }
    }
    let trouble = said.and_then(|said| said.trouble.as_deref());
    let players = said.and_then(|said| said.status.as_ref()).map(|status| {
        let count = status.players_online;
        strong(many!(count, "home.players_online", count), 20.0)
    });
    let nothing = said.is_some() && trouble.is_none() && players.is_none() && blocks.is_empty();
    let nothing = nothing.then(|| words(t!("home.nothing_to_show"), 15.0, look::INK_2));
    let again = app
        .api()
        .map(|_| steady(t!("home.look_again"), (!home.asking).then(|| send(Message::Again))));
    let top = row![column![].push(players).push(nothing).width(Length::Fill)].push(again);
    let top = top.spacing(16).align_y(Alignment::Center);
    let all = column![top]
        .push(trouble.map(|why| words(why, 14.0, look::BAD)))
        .push(Column::with_children(blocks).spacing(12))
        .spacing(12);
    let all =
        scrollable(all.padding(iced::Padding::from(5).right(16))).id(LIST).style(look::scroll);
    container(all.width(Length::Fill).height(Length::Fill)).padding([16, 23]).into()
}

#[cfg(test)]
pub mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    const EVENTS: &str = r#"{"days": 30, "page": 1, "per_page": 100, "total": 8, "items": [
        {"kind": "bonus", "key": "a", "name": "Gem Day", "description": "Gem boxes hold more.",
         "percent": null, "on": true, "starts_at": null, "ends_at": null},
        {"kind": "bonus", "key": "b", "name": "Later Day", "description": null, "percent": null,
         "on": false, "starts_at": "2026-12-26T11:00:00Z", "ends_at": null},
        {"kind": "season", "key": "c", "name": "Snowfest", "description": "Snow falls in the hub.",
         "percent": null, "on": true, "starts_at": "2026-12-15T11:00:00Z",
         "ends_at": "2027-01-05T11:00:00Z"},
        {"kind": "sale", "key": "d", "name": "A Sale", "description": null, "percent": 20,
         "on": false, "starts_at": "2026-12-26T11:00:00Z", "ends_at": null},
        {"kind": "event", "key": "e", "name": "Far Off", "description": null, "percent": null,
         "on": false, "starts_at": "2027-02-01T11:00:00Z", "ends_at": null},
        {"kind": "event", "key": "f", "name": "Lunar New Year", "description": null,
         "percent": null, "on": false, "starts_at": "2027-01-20T12:00:00+01:00", "ends_at": null},
        {"kind": "event", "key": "g", "name": null, "description": null, "percent": null,
         "on": false, "starts_at": "2027-01-01T11:00:00Z", "ends_at": null},
        {"kind": "event", "key": "h", "name": "No Day", "description": null, "percent": null,
         "on": false, "starts_at": null, "ends_at": null}]}"#;
    const WINNERS: &str = r#"{"contests": [
        {"board": 1, "name": "Highest Delve Depth", "period": "weekly",
         "ended_at": "2026-12-21T11:00:00Z", "total": 40, "first": [
            {"rank": 1, "id": 7, "name": "Amy", "score": 131.0},
            {"rank": 2, "id": 9, "name": "Bert", "score": 128.0},
            {"rank": 3, "id": 4, "name": "Cleo", "score": 90.5}]},
        {"board": 2, "name": "Nobody's", "period": "daily", "ended_at": null, "total": 0,
         "first": []}]}"#;

    pub fn full() -> Said {
        Said {
            status: Some(Status { players_online: 12 }),
            events: Some(serde_json::from_str(EVENTS).unwrap()),
            winners: Some(serde_json::from_str(WINNERS).unwrap()),
            trouble: None,
        }
    }

    pub fn bad() -> Said {
        Said { trouble: Some(t!("server.the_server_cannot_be_reached_check").into()), ..full() }
    }

    #[test]
    fn the_events_are_told_apart() {
        let events = full().events.unwrap();
        let names = |some: Vec<(&Event, &str)>| -> Vec<String> {
            some.into_iter().map(|(_, name)| name.to_owned()).collect()
        };
        assert_eq!(names(events.on(&["bonus"])), ["Gem Day"]);
        assert_eq!(names(events.on(&super::EVENTS)), ["Snowfest"]);
        assert_eq!(events.next().unwrap().1, "Lunar New Year");
        assert!(Events::default().next().is_none());
    }

    /// Answers one request for each of `answers`, and gives the address and what was asked.
    fn serve(answers: Vec<(u16, &'static str)>) -> (String, std::thread::JoinHandle<Vec<String>>) {
        let listens = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listens.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let answer = |(status, body): (u16, &str)| {
                let (mut stream, _) = listens.accept().unwrap();
                let mut head = Vec::new();
                let mut byte = [0];
                while !head.ends_with(b"\r\n\r\n") {
                    stream.read_exact(&mut byte).unwrap();
                    head.push(byte[0]);
                }
                let length = body.len();
                let said = format!(
                    "HTTP/1.1 {status} X\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
                );
                stream.write_all((said + body).as_bytes()).unwrap();
                String::from_utf8(head).unwrap()
            };
            answers.into_iter().map(answer).collect()
        });
        (address, asked)
    }

    #[test]
    fn a_part_that_is_off_is_left_out() {
        let off = r#"{"error": "off"}"#;
        let (address, asked) =
            serve(vec![(200, r#"{"players_online": 3}"#), (404, off), (200, WINNERS)]);
        let said = ask(&server::agent(), &format!("{address}/"));
        assert_eq!(said.status.unwrap().players_online, 3);
        assert!(said.events.is_none() && said.trouble.is_none());
        assert_eq!(said.winners.unwrap().contests.len(), 2);
        let asked = asked.join().unwrap();
        let lines: Vec<&str> = asked.iter().filter_map(|head| head.lines().next()).collect();
        assert_eq!(
            lines,
            [
                "GET /api/v1/status HTTP/1.1",
                "GET /api/v1/events?days=30&per_page=100 HTTP/1.1",
                "GET /api/v1/winners HTTP/1.1"
            ]
        );
        for head in asked {
            let head = head.to_lowercase();
            assert!(!head.contains("authorization") && !head.contains("cookie"));
        }
    }

    #[test]
    fn a_failed_part_leaves_the_others() {
        let status = r#"{"players_online": 3}"#;
        let (address, asked) = serve(vec![(200, status), (200, "<html>"), (200, WINNERS)]);
        let said = ask(&server::agent(), &address);
        asked.join().unwrap();
        assert!(said.status.is_some() && said.events.is_none() && said.winners.is_some());
        assert!(said.trouble.is_some());
        let (address, asked) = serve(vec![(500, "")]);
        assert!(ask(&server::agent(), &address).trouble.is_some());
        assert_eq!(asked.join().unwrap().len(), 1, "the rest is not asked for");
    }

    #[test]
    fn it_asks_by_itself_once_a_minute_at_most() {
        let (agent, mut home) = (server::agent(), Home::default());
        let one = "https://one.example.org";
        let _ = home.look(&agent, one, false);
        assert!(home.asking);
        home.said("https://two.example.org", full());
        assert!(home.asking && home.said.is_none(), "that was another server's");
        home.said(one, full());
        let _ = home.look(&agent, one, false);
        assert!(!home.asking);
        let _ = home.look(&agent, one, true);
        assert!(home.asking && home.said.is_some());
        let _ = home.look(&agent, "https://two.example.org", false);
        assert!(home.asking && home.said.is_none());
    }
}
