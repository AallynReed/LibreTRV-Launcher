//! One launcher at a time: a second one brings the first to the front and ends.

use std::fs::{self, File, TryLockError};
use std::path::Path;
use std::time::{Duration, Instant};

use iced::futures::channel::mpsc;

use crate::settings;

const LOCK: &str = "launcher.lock";

/// The file that asks the running launcher to show itself.
const SHOW: &str = "show";

/// The right to run, kept as long as the file is open. None when another launcher has it, which is
/// then asked to show itself. After an update the old one gets `wait` to end.
pub fn claim(own: &Path, wait: Duration) -> Option<File> {
    let since = Instant::now();
    let _ = fs::create_dir_all(own);
    let lock = File::create(own.join(LOCK)).ok()?;
    loop {
        match lock.try_lock() {
            Err(TryLockError::WouldBlock) if since.elapsed() < wait => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(TryLockError::WouldBlock) => {
                let _ = fs::write(own.join(SHOW), "");
                return None;
            }
            _ => {
                let _ = fs::remove_file(own.join(SHOW));
                return Some(lock);
            }
        }
    }
}

/// Says when another launcher was started.
pub fn calls() -> impl iced::futures::Stream<Item = ()> {
    iced::stream::channel(1, async move |mut call: mpsc::Sender<()>| {
        std::thread::spawn(move || {
            let show = settings::own_folder().join(SHOW);
            while !call.is_closed() {
                std::thread::sleep(Duration::from_millis(300));
                if show.exists() && fs::remove_file(&show).is_ok() {
                    let _ = call.try_send(());
                }
            }
        });
        std::future::pending::<()>().await;
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_launcher_calls_the_first() {
        let own = tempfile::tempdir().unwrap();
        let first = claim(own.path(), Duration::ZERO).unwrap();
        assert!(claim(own.path(), Duration::ZERO).is_none());
        assert!(own.path().join(SHOW).exists());
        drop(first);
        assert!(claim(own.path(), Duration::ZERO).is_some());
        assert!(!own.path().join(SHOW).exists());
    }
}
