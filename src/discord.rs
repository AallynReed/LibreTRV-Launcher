//! The status that Discord shows while a game runs, over the pipe that Discord has on this PC.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use serde_json::{Value, json};

/// Discord's pipes, with a number from 0 to 9 after it.
#[cfg(not(test))]
pub const PIPE: &str = r"\\.\pipe\discord-ipc-";
/// Never the real ones.
#[cfg(test)]
pub const PIPE: &str = r"\\.\pipe\libretrv-launcher-no-discord-";

/// How often it is told again, or looked for when it is not there.
const AGAIN: Duration = Duration::from_secs(15);
const ANSWER_MAX: u32 = 64 * 1024;

const HELLO: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// The application id that the status is shown for.
    pub app: String,
    pub server: String,
}

/// Whether `app` is an application id of Discord's.
pub fn is_app(app: &str) -> bool {
    (15..=20).contains(&app.len()) && app.bytes().all(|byte| byte.is_ascii_digit())
}

/// Tells Discord from a thread of its own, which starts with the first status.
#[derive(Default)]
pub struct Discord {
    now: Option<Status>,
    say: Option<Sender<Option<Status>>>,
}

impl Discord {
    pub fn show(&mut self, status: Option<Status>) {
        if status == self.now {
            return;
        }
        self.now.clone_from(&status);
        let say = self.say.get_or_insert_with(|| {
            let (say, hear) = mpsc::channel();
            std::thread::spawn(move || run(&hear, PIPE, AGAIN));
            say
        });
        let _ = say.send(status);
    }

    #[cfg(test)]
    pub fn now(&self) -> Option<&Status> {
        self.now.as_ref()
    }
}

/// Keeps Discord showing the last status heard, until the launcher ends.
fn run(hear: &Receiver<Option<Status>>, pipe: &str, again: Duration) {
    let mut wanted: Option<Status> = None;
    let mut open: Option<(String, Pipe)> = None;
    loop {
        match &wanted {
            Some(status) => {
                if open.as_ref().is_some_and(|(app, _)| *app != status.app) {
                    open = None;
                }
                if open.is_none() {
                    open = Pipe::find(pipe, &status.app).map(|pipe| (status.app.clone(), pipe));
                }
                if let Some((_, pipe)) = &mut open
                    && pipe.show(Some(&status.server)).is_err()
                {
                    open = None;
                }
            }
            None => {
                if let Some((_, mut pipe)) = open.take() {
                    let _ = pipe.show(None);
                }
            }
        }
        let next = match wanted {
            Some(_) => hear.recv_timeout(again),
            None => hear.recv().map_err(RecvTimeoutError::from),
        };
        match next {
            Ok(status) => wanted = status,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// An open pipe. Each thing said is answered before the next is.
struct Pipe {
    file: File,
    said: u64,
}

impl Pipe {
    /// The first of the pipes that answers.
    fn find(pipe: &str, app: &str) -> Option<Self> {
        (0..10).find_map(|number| {
            let file = OpenOptions::new().read(true).write(true).open(format!("{pipe}{number}"));
            let mut pipe = Self { file: file.ok()?, said: 0 };
            pipe.write(HELLO, &json!({ "v": 1, "client_id": app })).ok()?;
            pipe.answer().ok()?;
            Some(pipe)
        })
    }

    fn show(&mut self, server: Option<&str>) -> io::Result<()> {
        self.said += 1;
        let activity = server.map(|server| {
            let words: String = t!("discord.playing_on", server).chars().take(128).collect();
            json!({ "details": words })
        });
        let args = json!({ "pid": std::process::id(), "activity": activity });
        let nonce = self.said.to_string();
        self.write(FRAME, &json!({ "cmd": "SET_ACTIVITY", "args": args, "nonce": nonce }))?;
        while self.answer()?["nonce"] != nonce.as_str() {}
        Ok(())
    }

    fn write(&mut self, kind: u32, body: &Value) -> io::Result<()> {
        let body = body.to_string();
        let mut frame = kind.to_le_bytes().to_vec();
        frame.extend((body.len() as u32).to_le_bytes());
        frame.extend(body.as_bytes());
        self.file.write_all(&frame)
    }

    fn answer(&mut self) -> io::Result<Value> {
        loop {
            let mut head = [0; 8];
            self.file.read_exact(&mut head)?;
            let [a, b, c, d, long @ ..] = head;
            let (kind, long) = (u32::from_le_bytes([a, b, c, d]), u32::from_le_bytes(long));
            if long > ANSWER_MAX {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut body = vec![0; long as usize];
            self.file.read_exact(&mut body)?;
            let body: Value = serde_json::from_slice(&body)?;
            match kind {
                FRAME => return Ok(body),
                PING => self.write(PONG, &body)?,
                CLOSE => return Err(io::ErrorKind::ConnectionAborted.into()),
                _ => return Err(io::ErrorKind::InvalidData.into()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Command, Stdio};

    use super::*;

    /// A pipe that answers as Discord does, asks for a pong before it takes a status, and writes
    /// down what it hears.
    const STAND_IN: &str = r#"
$ErrorActionPreference = 'Stop'
$pipe = New-Object IO.Pipes.NamedPipeServerStream($env:TRV_PIPE, 'InOut', 1)
[Console]::Out.WriteLine('ready')
$pipe.WaitForConnection()
$from = New-Object IO.BinaryReader($pipe)
$to = New-Object IO.BinaryWriter($pipe)
function Hear {
  $kind = $from.ReadUInt32()
  $body = [Text.Encoding]::UTF8.GetString($from.ReadBytes($from.ReadUInt32()))
  [Console]::Out.WriteLine("$kind $body")
  $body
}
function Say($kind, $body) {
  $bytes = [Text.Encoding]::UTF8.GetBytes($body)
  $to.Write([uint32]$kind); $to.Write([uint32]$bytes.Length); $to.Write($bytes); $to.Flush()
}
try {
  Hear | Out-Null
  Say 1 '{"cmd":"DISPATCH","evt":"READY","nonce":null}'
  while ($true) {
    $asked = Hear | ConvertFrom-Json
    Say 3 '{"ping":1}'
    Hear | Out-Null
    Say 1 ('{"cmd":"SET_ACTIVITY","nonce":"' + $asked.nonce + '"}')
  }
} catch [IO.EndOfStreamException] { [Console]::Out.WriteLine('closed') }
"#;

    struct StandIn {
        child: Child,
        said: std::io::Lines<BufReader<std::process::ChildStdout>>,
    }

    impl StandIn {
        fn new(pipe: &str) -> Self {
            let mut child = Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", STAND_IN])
                .env("TRV_PIPE", pipe.trim_start_matches(r"\\.\pipe\"))
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let said = BufReader::new(child.stdout.take().unwrap()).lines();
            let mut new = Self { child, said };
            assert_eq!(new.next(), "ready");
            new
        }

        fn next(&mut self) -> String {
            self.said.next().unwrap().unwrap()
        }

        fn heard(&mut self) -> (u32, Value) {
            let line = self.next();
            let (kind, body) = line.split_once(' ').unwrap();
            (kind.parse().unwrap(), serde_json::from_str(body).unwrap())
        }
    }

    impl Drop for StandIn {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    #[test]
    fn the_status_is_shown_and_taken_away() {
        let pipe = format!(r"\\.\pipe\libretrv-test-{}-", std::process::id());
        let mut there = StandIn::new(&format!("{pipe}3"));
        let (say, hear) = mpsc::channel();
        let run = std::thread::spawn({
            let pipe = pipe.clone();
            move || run(&hear, &pipe, Duration::from_millis(200))
        });
        let app = "123456789012345678".to_owned();
        say.send(Some(Status { app: app.clone(), server: "Example".into() })).unwrap();
        assert_eq!(there.heard(), (HELLO, json!({ "v": 1, "client_id": app })));
        let (kind, asked) = there.heard();
        assert_eq!((kind, &asked["cmd"]), (FRAME, &json!("SET_ACTIVITY")));
        let activity = json!({ "details": "Playing on Example" });
        let args = json!({ "pid": std::process::id(), "activity": activity });
        assert_eq!(asked["args"], args, "nothing else is told");
        assert_eq!(there.heard(), (PONG, json!({ "ping": 1 })));
        let (_, again) = there.heard();
        assert_eq!(again["args"], args, "it is told again");
        say.send(None).unwrap();
        loop {
            let (kind, asked) = there.heard();
            if kind == FRAME && asked["args"]["activity"].is_null() {
                break;
            }
        }
        assert_eq!(there.heard().0, PONG);
        assert_eq!(there.next(), "closed");
        drop(say);
        run.join().unwrap();
    }

    #[test]
    fn it_waits_for_a_discord_that_starts_later() {
        let pipe = format!(r"\\.\pipe\libretrv-test-later-{}-", std::process::id());
        let (say, hear) = mpsc::channel();
        say.send(Some(Status { app: "1".repeat(18), server: "A".into() })).unwrap();
        let run = std::thread::spawn({
            let pipe = pipe.clone();
            move || run(&hear, &pipe, Duration::from_millis(50))
        });
        std::thread::sleep(Duration::from_millis(200));
        let mut there = StandIn::new(&format!("{pipe}0"));
        assert_eq!(there.heard().0, HELLO);
        drop(there);
        drop(say);
        run.join().unwrap();
    }

    #[test]
    fn an_application_id_is_a_number() {
        assert!(is_app("123456789012345678"));
        for bad in ["", "123", "12345678901234567x", "1234567890123456789012"] {
            assert!(!is_app(bad), "{bad}");
        }
    }
}
