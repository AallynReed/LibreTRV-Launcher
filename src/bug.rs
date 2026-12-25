//! Reports about what does not work: the player writes what happened, sees what goes with it, and
//! sends it with a press. No account is named; a key that the server gives tells later how a report
//! stands.

use iced::widget::text_editor::{Action, Content};
use iced::widget::{
    center, checkbox, column, container, mouse_area, opaque, operation, row, scrollable, space,
    text_editor,
};
use iced::{Alignment, Color, Length, Task};
use serde::{Deserialize, Serialize};
use ureq::Agent;

use crate::app;
use crate::keys::{self, reach};
use crate::log;
use crate::look::{self, strong, words};
use crate::server::{self, ServerInfo};
use crate::settings::Sent;
use crate::view::{Part, plain};

/// The longest text that the server takes, in characters.
const SAID_MAX: usize = 2000;
/// The most bytes of details and log that go with it.
pub const DETAILS_MAX: usize = 24 * 1024;
/// The reports kept in mind for each server.
pub const KEPT: usize = 20;
const ANSWER_MAX: u64 = 64 * 1024;

const LIST: &str = "bug-list";
/// The field for what happened.
pub const SAID: &str = "bug-said";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Open,
    Fixed,
    Closed,
    Gone,
}

/// How a report stands.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Stand {
    pub state: State,
    #[serde(default)]
    pub answer: Option<String>,
}

#[derive(Clone)]
pub enum Message {
    Open,
    Close,
    Write(Action),
    /// Moves in the details, which nobody writes in.
    Look(Action),
    WithDetails(bool),
    Send,
    /// The report went to this server, which gave its key.
    Went(String, String, Result<String, String>),
    /// How the reports with these keys stand.
    Stand(Vec<String>, Result<Vec<Stand>, String>),
}

/// What is sent.
#[derive(Clone, Serialize)]
pub struct Report {
    said: String,
    details: String,
}

#[derive(Default)]
pub struct Page {
    pub open: bool,
    said: Content,
    details: Content,
    with_details: bool,
    pub sending: bool,
    went: bool,
    trouble: Option<String>,
    /// The reports sent before, the newest first.
    sent: Vec<(Sent, Option<Stand>)>,
}

fn say(message: Message) -> app::Message {
    app::Message::Bug(message)
}

/// `text` with the plain line ends and characters that the server takes.
fn tidy(text: &str) -> String {
    let text = text.replace("\r\n", "\n");
    text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect()
}

/// What goes with a report: `about` the launcher and the end of its `log`.
pub fn details(about: &str, log: &str, names: &[&str]) -> String {
    let about = tidy(&log::scrub(about, names));
    let log = tidy(&log::scrub(log, names));
    let room = DETAILS_MAX.saturating_sub(about.len() + 1);
    format!("{about}\n{}", log::end(&log, room)).trim_end().to_owned()
}

impl Page {
    /// Shows the page with `details` and the reports `sent` before; what was written stays.
    pub fn show(&mut self, details: &str, sent: Vec<Sent>) {
        self.open = true;
        self.with_details = true;
        self.details = Content::with_text(details);
        (self.went, self.trouble) = (false, None);
        self.sent = sent.into_iter().map(|sent| (sent, None)).collect();
    }

    pub fn keys(&self) -> Vec<String> {
        self.sent.iter().map(|(sent, _)| sent.key.clone()).collect()
    }

    pub fn write(&mut self, action: Action) {
        self.went = false;
        self.said.perform(action);
    }

    pub fn look(&mut self, action: Action) {
        if !action.is_edit() {
            self.details.perform(action);
        }
    }

    pub fn set_with_details(&mut self, with: bool) {
        self.with_details = with;
    }

    /// The report as it is on the page, none when it cannot be sent.
    pub fn report(&self) -> Option<Report> {
        let said = tidy(&self.said.text()).trim().to_owned();
        let fits = (1..=SAID_MAX).contains(&said.chars().count());
        let details = if self.with_details { tidy(&self.details.text()) } else { String::new() };
        (fits && !self.sending).then_some(Report { said, details })
    }

    pub fn begin(&mut self) {
        self.sending = true;
        (self.went, self.trouble) = (false, None);
    }

    pub fn failed(&mut self, why: String) {
        self.sending = false;
        self.trouble = Some(why);
    }

    /// The report went, and is `sent` when it belongs to the server that is open.
    pub fn done(&mut self, sent: Option<Sent>) {
        self.sending = false;
        self.went = true;
        self.said = Content::new();
        let open = Stand { state: State::Open, answer: None };
        self.sent.splice(..0, sent.map(|sent| (sent, Some(open))));
    }

    /// Notes how the reports with `keys` stand; the keys of those that the server keeps no more.
    pub fn stand(&mut self, keys: &[String], told: Result<Vec<Stand>, String>) -> Vec<String> {
        let told = match told {
            Ok(told) => told,
            Err(why) => {
                self.trouble = Some(why);
                return Vec::new();
            }
        };
        let mut gone = Vec::new();
        for (key, stand) in keys.iter().zip(told) {
            if stand.state == State::Gone {
                gone.push(key.clone());
            }
            if let Some(row) = self.sent.iter_mut().find(|(sent, _)| sent.key == *key) {
                row.1 = Some(stand);
            }
        }
        gone
    }
}

impl Report {
    /// What the list calls the report.
    pub fn title(&self) -> String {
        look::short(&self.said.split_whitespace().collect::<Vec<_>>().join(" "), 80)
    }
}

fn post<T: serde::de::DeserializeOwned>(
    agent: &Agent,
    info: &ServerInfo,
    path: &str,
    body: &impl Serialize,
) -> Result<T, String> {
    let url = format!("{}/launcher/bugs{path}", info.login.trim_end_matches('/'));
    let body = serde_json::to_vec(body).map_err(|error| error.to_string())?;
    let ask = agent.post(url).header("Content-Type", "application/json");
    let mut answer = ask.send(&body[..]).map_err(|error| server::unreachable(&error))?;
    match answer.status().as_u16() {
        200 => {}
        429 => return Err(t!("bug.you_sent_several").into()),
        503 => return Err(t!("bug.the_server_is_full").into()),
        status => return Err(t!("server.the_server_answered_with_error", status)),
    }
    let body = answer.body_mut().with_config().limit(ANSWER_MAX);
    let text = body.read_to_vec().map_err(|error| server::unreachable(&error))?;
    serde_json::from_slice(&text)
        .map_err(|_| t!("account.the_servers_answer_cannot_be_used").into())
}

/// Sends `report`; its key.
pub fn send(agent: &Agent, info: &ServerInfo, report: &Report) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Kept {
        key: String,
    }
    post::<Kept>(agent, info, "", report).map(|kept| kept.key)
}

/// How the reports with `keys` stand.
pub fn ask(agent: &Agent, info: &ServerInfo, keys: &[String]) -> Result<Vec<Stand>, String> {
    #[derive(Deserialize)]
    struct Told {
        reports: Vec<Stand>,
    }
    let told: Told = post(agent, info, "/state", &serde_json::json!({ "keys": keys }))?;
    if told.reports.len() != keys.len() {
        return Err(t!("account.the_servers_answer_cannot_be_used").into());
    }
    Ok(told.reports)
}

/// Starts at the top, in the field for what happened.
pub fn focus() -> Task<app::Message> {
    let top = operation::snap_to(LIST, scrollable::RelativeOffset::START);
    keys::let_go().chain(top).chain(operation::focus(SAID))
}

fn before<'a>((sent, stand): &'a (Sent, Option<Stand>)) -> Part<'a> {
    let (state, colour) = match stand.as_ref().map(|stand| stand.state) {
        None => ("", look::INK_2),
        Some(State::Open) => (t!("bug.open"), look::INK),
        Some(State::Fixed) => (t!("bug.fixed"), look::INK),
        Some(State::Closed) => (t!("bug.closed"), look::INK_2),
        Some(State::Gone) => (t!("bug.gone"), look::INK_2),
    };
    let answer = stand.as_ref().and_then(|stand| stand.answer.as_deref());
    let about = column![
        words(sent.said.as_str(), 15.0, look::INK),
        words(sent.at.as_str(), 13.0, look::INK_2),
    ]
    .push(answer.map(|answer| words(t!("bug.answer", answer), 14.0, look::INK)));
    let line = row![about.width(Length::Fill), words(state, 14.0, colour)].spacing(16);
    container(line).padding([8, 14]).width(Length::Fill).style(look::card).into()
}

/// The height of an editor for `lines`. The software renderer draws a line that fits in part past its
/// place, so there is no room for a part of one.
fn high(lines: u8, line: f32) -> f32 {
    f32::from(lines) * line + 14.0
}

pub fn view(page: &Page) -> Part<'_> {
    let caption = |text| words(text, 14.0, look::INK_2);
    let said = text_editor(&page.said)
        .id(SAID)
        .placeholder(t!("bug.what_did_you_do"))
        .on_action(|action| say(Message::Write(action)))
        .height(high(5, 20.0))
        .line_height(iced::Pixels(20.0))
        .padding([9, 12])
        .size(15)
        .font(look::font())
        .style(look::editor);
    let tick = checkbox(page.with_details)
        .label(t!("bug.send_the_log_too"))
        .on_toggle(|with| say(Message::WithDetails(with)))
        .size(18)
        .text_size(15)
        .style(look::check)
        .font(look::font());
    let details = page.with_details.then(|| {
        text_editor(&page.details)
            .on_action(|action| say(Message::Look(action)))
            .height(high(9, 17.0))
            .line_height(iced::Pixels(17.0))
            .padding([9, 12])
            .size(13)
            .font(look::font())
            .style(look::editor)
    });
    let count = tidy(&page.said.text()).trim().chars().count();
    let long = (count > SAID_MAX)
        .then(|| words(t!("bug.too_long", count, most = SAID_MAX), 14.0, look::BAD));
    let mut parts = column![strong(t!("bug.what_happened"), 15.0), said]
        .push(long)
        .push(caption(t!("bug.only_this_is_sent")))
        .push(reach(tick, true))
        .push(details);
    if !page.sent.is_empty() {
        parts = parts.push(strong(t!("bug.your_reports"), 15.0));
        parts = parts.extend(page.sent.iter().map(before));
    }
    let told: Part = match &page.trouble {
        Some(why) => words(why.as_str(), 14.0, look::BAD).width(Length::Fill).into(),
        None if page.sending => caption(t!("bug.sending")).width(Length::Fill).into(),
        None if page.went => caption(t!("bug.it_is_sent")).width(Length::Fill).into(),
        None => space::horizontal().into(),
    };
    let press = page.report().map(|_| say(Message::Send));
    let foot = row![
        plain(t!("bug.send"), press),
        told,
        plain(t!("view.close"), Some(say(Message::Close))),
    ];
    // Room for the ring around the first and the last of them.
    let parts = parts.spacing(10).padding(iced::Padding::from([5, 5]).right(18));
    let card = column![
        strong(t!("view.report_a_problem"), 20.0),
        scrollable(parts).id(LIST).style(look::scroll).width(Length::Fill).height(Length::Fill),
        foot.spacing(14).align_y(Alignment::Center),
    ];
    let card = container(card.spacing(12))
        .id(keys::OVER)
        .padding(24)
        .width(Length::Fixed(680.0))
        .height(Length::Fill)
        .max_height(700)
        .style(look::dialog);
    let dim = |_: &iced::Theme| look::painted(Color { a: 0.65, ..Color::BLACK });
    opaque(mouse_area(center(opaque(card)).padding(24).style(dim)))
}

#[cfg(test)]
pub mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    use iced::widget::text_editor::Edit;

    use super::*;

    pub fn written(text: &str) -> Message {
        Message::Write(Action::Edit(Edit::Paste(Arc::new(text.to_owned()))))
    }

    /// Answers one request with `status` and `body`; the request.
    fn serve(status: u16, body: &'static str) -> (ServerInfo, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let login = format!("http://{}", listener.local_addr().unwrap());
        let info =
            format!(r#"{{"name":"Example","login":"{login}","game":"example.org:1","build":"X"}}"#);
        let served = std::thread::spawn(move || {
            let (mut from, _) = listener.accept().unwrap();
            let mut asked = Vec::new();
            loop {
                let mut part = [0; 4096];
                let read = from.read(&mut part).unwrap();
                asked.extend_from_slice(&part[..read]);
                let text = String::from_utf8_lossy(&asked).to_lowercase();
                let Some((head, sent)) = text.split_once("\r\n\r\n") else { continue };
                let length = head.split("content-length: ").nth(1).unwrap();
                let length: usize = length.lines().next().unwrap().parse().unwrap();
                if sent.len() >= length {
                    break;
                }
            }
            let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}", body.len());
            write!(from, "{head}\r\nConnection: close\r\n\r\n{body}").unwrap();
            String::from_utf8(asked).unwrap()
        });
        (serde_json::from_str(&info).unwrap(), served)
    }

    #[test]
    fn what_is_seen_is_what_is_sent() {
        let mut page = Page::default();
        let log = "one\r\ntwo \u{1b}x\n";
        page.show(&details("Launcher 1\n", log, &["anna"]), Vec::new());
        assert!(page.report().is_none(), "nothing is written");
        let Message::Write(write) = written("It stops.\nAgain.") else { unreachable!() };
        page.write(write);
        page.look(Action::Edit(Edit::Insert('x')));
        page.look(Action::SelectAll);
        assert_eq!(page.details.text().replace("\r\n", "\n"), "Launcher 1\n\none\ntwo x");
        let report = page.report().unwrap();
        let (info, served) = serve(200, r#"{"key":"k1"}"#);
        assert_eq!(send(&server::agent(), &info, &report).as_deref(), Ok("k1"));
        let asked = served.join().unwrap();
        assert!(asked.starts_with("POST /launcher/bugs HTTP/1.1\r\n"), "{asked}");
        let body: serde_json::Value =
            serde_json::from_str(asked.split_once("\r\n\r\n").unwrap().1).unwrap();
        let seen = serde_json::json!({
            "said": "It stops.\nAgain.", "details": "Launcher 1\n\none\ntwo x"
        });
        assert_eq!(body, seen);
        page.set_with_details(false);
        assert_eq!(page.report().unwrap().details, "");
        page.begin();
        assert!(page.report().is_none(), "one at a time");
        page.failed("No.".into());
        let Message::Write(write) = written(&"a".repeat(SAID_MAX)) else { unreachable!() };
        page.write(write);
        assert!(page.report().is_none(), "too long");
    }

    #[test]
    fn details_keep_the_end_of_a_long_log() {
        let log: String = (0..5000).map(|number| format!("line {number}\n")).collect();
        let details = details("Launcher 1\n", &log, &[]);
        assert!(details.len() <= DETAILS_MAX && details.len() > DETAILS_MAX - 100);
        assert!(details.starts_with("Launcher 1\n\nline ") && details.ends_with("line 4999"));
    }

    #[test]
    fn a_server_says_how_reports_stand() {
        let agent = server::agent();
        let keys = ["k1".to_owned(), "k2".to_owned()];
        let told = r#"{"reports":[{"state":"fixed","answer":"Update."},{"state":"gone"}]}"#;
        let (info, served) = serve(200, told);
        let stands = ask(&agent, &info, &keys).unwrap();
        assert!(served.join().unwrap().ends_with(r#"{"keys":["k1","k2"]}"#));
        assert_eq!(stands[0].answer.as_deref(), Some("Update."));
        let sent = |key: &str| Sent {
            server: "s".into(),
            key: key.into(),
            at: "2030-01-01".into(),
            said: "It stops.".into(),
        };
        let mut page = Page::default();
        page.show("", vec![sent("k1"), sent("k2")]);
        assert_eq!(page.stand(&keys, Ok(stands)), ["k2"]);
        assert_eq!(page.sent[0].1.as_ref().unwrap().state, State::Fixed);

        let (info, _) = serve(200, r#"{"reports":[]}"#);
        assert!(ask(&agent, &info, &keys).is_err(), "it left some out");
        for (status, why) in
            [(429, t!("bug.you_sent_several")), (503, t!("bug.the_server_is_full"))]
        {
            let (info, _) = serve(status, "x");
            assert_eq!(ask(&agent, &info, &keys).unwrap_err(), why);
        }
    }
}
