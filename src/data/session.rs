//! Authenticated x.com web session (cookies harvested at login).

use std::fmt;

use serde::{Deserialize, Serialize};

/// Authenticated web session harvested from x.com cookies.
///
/// FROZEN CONTRACT shared by `auth` (producer) and `api` (consumer).
/// `Debug` redacts every secret so a session can never leak into logs.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub auth_token: String,
    pub ct0: String,
    /// `twid` cookie, e.g. "u%3D12345"; holds the logged-in user id.
    pub twid: Option<String>,
    /// Any other x.com cookies captured at login (name, value).
    pub extra_cookies: Vec<(String, String)>,
    pub user_agent: Option<String>,
}

impl Session {
    /// Numeric id of the logged-in account, decoded from the `twid` cookie.
    pub fn user_id(&self) -> Option<String> {
        self.twid.as_deref().map(|twid| {
            twid.trim_start_matches("u%3D")
                .trim_start_matches("u=")
                .to_owned()
        })
    }
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let cookie_names: Vec<&str> = self
            .extra_cookies
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        f.debug_struct("Session")
            .field("auth_token", &"<redacted>")
            .field("ct0", &"<redacted>")
            .field("twid", &self.twid)
            .field("extra_cookies", &cookie_names)
            .field("user_agent", &self.user_agent)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::Session;

    #[test]
    fn user_id_decodes_both_twid_encodings() {
        let encoded = Session {
            twid: Some("u%3D42".to_owned()),
            ..Session::default()
        };
        let plain = Session {
            twid: Some("u=7".to_owned()),
            ..Session::default()
        };
        assert_eq!(encoded.user_id().as_deref(), Some("42"));
        assert_eq!(plain.user_id().as_deref(), Some("7"));
    }

    #[test]
    fn debug_never_prints_secrets() {
        let session = Session {
            auth_token: "secret-token".to_owned(),
            ct0: "secret-ct0".to_owned(),
            extra_cookies: vec![("kdt".to_owned(), "secret-kdt".to_owned())],
            ..Session::default()
        };
        let printed = format!("{session:?}");
        assert!(!printed.contains("secret"));
        assert!(printed.contains("kdt"));
    }
}
