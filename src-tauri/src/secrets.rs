//! The player's UEX secret key and optional own app token, in the OS credential
//! store only (Windows Credential Manager, Secret Service on Linux). Values never
//! go to the UI, to logs or to files; the UI only learns whether one is set.

use keyring::Entry;

const SERVICE: &str = "TDD Uplink";

#[derive(Clone, Copy)]
pub enum Secret {
    /// 40 characters, from the player's UEX profile; needed for Ledger sharing and Submissions.
    SecretKey,
    /// The player's own UEX app token; overrides the built-in one.
    AppToken,
}

impl Secret {
    fn account(self) -> &'static str {
        match self {
            Secret::SecretKey => "uex-secret-key",
            Secret::AppToken => "uex-app-token",
        }
    }

    /// Trust boundary: the value comes from a paste box.
    pub fn validate(self, value: &str) -> Result<String, String> {
        let v = value.trim();
        if v.is_empty() || v.chars().any(char::is_whitespace) {
            return Err("Paste the value without spaces.".into());
        }
        if !v.chars().all(|c| c.is_ascii_graphic()) {
            return Err("That doesn't look like a UEX key.".into());
        }
        if matches!(self, Secret::SecretKey) && v.len() != 40 {
            return Err("A UEX secret key is 40 characters long.".into());
        }
        Ok(v.to_string())
    }
}

fn entry(s: Secret) -> Result<Entry, String> {
    Entry::new(SERVICE, s.account()).map_err(|e| format!("Credential store unavailable: {e}"))
}

pub fn get(s: Secret) -> Result<Option<String>, String> {
    match entry(s)?.get_password() {
        Ok(v) => Ok(Some(v)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(format!("Could not read the credential store: {e}")),
    }
}

pub fn set(s: Secret, value: &str) -> Result<(), String> {
    let v = s.validate(value)?;
    entry(s)?
        .set_password(&v)
        .map_err(|e| format!("Could not save to the credential store: {e}"))
}

pub fn clear(s: Secret) -> Result<(), String> {
    match entry(s)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(format!("Could not remove from the credential store: {e}")),
    }
}

/// TDD Uplink's own app token, embedded by release CI from a GitHub Actions secret.
/// Builds from source without it fall back to the player's own token (or none: reads still work).
pub fn builtin_app_token() -> Option<&'static str> {
    option_env!("UEX_APP_TOKEN").filter(|t| !t.trim().is_empty())
}

/// The player's own token wins over the built-in one.
pub fn effective_app_token() -> Option<String> {
    get(Secret::AppToken)
        .ok()
        .flatten()
        .or_else(|| builtin_app_token().map(String::from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_key_must_be_40_chars() {
        let key = "a".repeat(40);
        assert_eq!(Secret::SecretKey.validate(&format!("  {key}\n")), Ok(key));
        assert!(Secret::SecretKey.validate(&"a".repeat(39)).is_err());
        assert!(Secret::SecretKey.validate("").is_err());
        assert!(
            Secret::SecretKey
                .validate(&format!("{} b", "a".repeat(38)))
                .is_err()
        );
    }

    #[test]
    fn app_token_any_length_but_no_spaces() {
        assert!(Secret::AppToken.validate("abc123").is_ok());
        assert!(Secret::AppToken.validate("abc 123").is_err());
        assert!(Secret::AppToken.validate("äöü").is_err());
    }
}
