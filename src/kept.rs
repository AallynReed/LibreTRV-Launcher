//! The token of a kept sign-in, in Windows' Credential Manager: encrypted for the Windows user,
//! one per server.

use keyring::{Entry, Error};
use zeroize::Zeroizing;

const SERVICE: &str = "LibreTRV Launcher";

pub fn load(server: &str) -> Option<Zeroizing<String>> {
    let token = Entry::new(SERVICE, server).ok()?.get_password().ok()?;
    Some(Zeroizing::new(token))
}

pub fn save(server: &str, token: &str) -> Result<(), String> {
    let saved = Entry::new(SERVICE, server).and_then(|entry| entry.set_password(token));
    saved.map_err(|error| format!("Windows could not keep the sign-in: {error}."))
}

pub fn forget(server: &str) -> Result<(), String> {
    match Entry::new(SERVICE, server).and_then(|entry| entry.delete_credential()) {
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
        assert!(load(&server).is_none());
        save(&server, "one").unwrap();
        save(&server, "two").unwrap();
        assert_eq!(load(&server).unwrap().as_str(), "two");
        forget(&server).unwrap();
        forget(&server).unwrap();
        assert!(load(&server).is_none());
    }
}
