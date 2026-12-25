//! The token of a kept sign-in, in Windows' Credential Manager: encrypted for the Windows user,
//! one per account.

use std::sync::{Mutex, PoisonError};

use keyring::{Entry, Error};
use zeroize::Zeroizing;

const SERVICE: &str = "LibreTRV Launcher";

/// Runs `job` on an entry alone: Windows mixes up what several threads ask of it at once.
fn with<T>(
    server: &str,
    name: &str,
    job: impl FnOnce(Entry) -> Result<T, Error>,
) -> Result<T, Error> {
    static ONE: Mutex<()> = Mutex::new(());
    let _alone = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    job(Entry::new(SERVICE, format!("{server} {name}").trim_end())?)
}

pub fn load(server: &str, name: &str) -> Option<Zeroizing<String>> {
    let token = with(server, name, |entry| entry.get_password()).ok()?;
    Some(Zeroizing::new(token))
}

pub fn save(server: &str, name: &str, token: &str) -> Result<(), String> {
    let saved = with(server, name, |entry| entry.set_password(token));
    saved.map_err(|error| format!("Windows could not keep the sign-in: {error}."))
}

/// Moves the one sign-in that older launchers kept for a server to its account, `name`.
pub fn adopt(server: &str, name: &str) -> bool {
    let old = load(server, "").filter(|_| !name.is_empty());
    let moved = old.is_some_and(|token| save(server, name, &token).is_ok());
    moved && forget(server, "").is_ok()
}

pub fn forget(server: &str, name: &str) -> Result<(), String> {
    match with(server, name, |entry| entry.delete_credential()) {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(error) => Err(format!("Windows could not forget the sign-in: {error}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_kept_until_forgotten() {
        let server = format!("https://test-{}.invalid", std::process::id());
        forget(&server, "a").unwrap();
        assert!(load(&server, "a").is_none());
        save(&server, "a", "one").unwrap();
        save(&server, "a", "two").unwrap();
        save(&server, "b", "three").unwrap();
        assert_eq!(load(&server, "a").unwrap().as_str(), "two");
        forget(&server, "a").unwrap();
        forget(&server, "a").unwrap();
        assert!(load(&server, "a").is_none());
        assert_eq!(load(&server, "b").unwrap().as_str(), "three");
        forget(&server, "b").unwrap();
    }

    #[test]
    fn an_older_sign_in_moves_to_its_account() {
        let server = format!("https://test-old-{}.invalid", std::process::id());
        save(&server, "", "one").unwrap();
        assert!(!adopt(&server, ""));
        assert!(adopt(&server, "a") && !adopt(&server, "a"));
        assert_eq!(load(&server, "a").unwrap().as_str(), "one");
        forget(&server, "a").unwrap();
    }
}
