//! Download tickets: a signed, short-lived permission to download one
//! archive, carried in the download URL so the browser saves the file
//! itself, streamed, instead of the page holding it in memory.
//!
//! A ticket is a token signed with the server's JWT secret whose audience
//! is [`AUDIENCE`]; an access token has none, so neither passes for the
//! other.

use chrono::{DateTime, Duration, Utc};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};

const AUDIENCE: &str = "broccoli-archive-download";

/// How long a ticket stays valid: long enough to start the download it was
/// issued for. A download once started runs to its end.
pub const TICKET_TTL: Duration = Duration::seconds(60);

#[derive(Debug, Serialize, Deserialize)]
struct Claims {
    aud: String,
    /// The archive.
    archive: i32,
    /// Who the ticket was issued to.
    uid: i32,
    /// The sign-in session it was issued under: a logout ends the ticket too.
    sid: i64,
    /// When it was issued (the platform clock): a credential change after
    /// that ends it.
    iat: i64,
    exp: i64,
}

/// Who a valid ticket was issued to, and under which session and when.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holder {
    pub user_id: i32,
    pub session_id: i64,
    pub issued_at: i64,
}

pub fn issue(
    archive: i32,
    user_id: i32,
    session_id: i64,
    now: DateTime<Utc>,
    secret: &str,
) -> anyhow::Result<String> {
    let claims = Claims {
        aud: AUDIENCE.to_string(),
        archive,
        uid: user_id,
        sid: session_id,
        iat: now.timestamp(),
        exp: (now + TICKET_TTL).timestamp(),
    };
    Ok(encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )?)
}

/// Who a ticket for `archive` was issued to, if it is one, signed with
/// `secret` and unexpired at `now` (the platform clock).
pub fn verify(ticket: &str, archive: i32, now: DateTime<Utc>, secret: &str) -> Option<Holder> {
    let mut validation = Validation::default();
    // The library reads this host's clock; `exp` is compared here instead.
    validation.validate_exp = false;
    validation.set_audience(&[AUDIENCE]);
    validation.set_required_spec_claims(&["aud", "exp"]);
    let claims = decode::<Claims>(
        ticket,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )
    .ok()?
    .claims;
    (claims.archive == archive && claims.exp > now.timestamp()).then_some(Holder {
        user_id: claims.uid,
        session_id: claims.sid,
        issued_at: claims.iat,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(secs, 0).unwrap()
    }

    #[test]
    fn a_ticket_opens_its_own_archive_until_it_expires() {
        let now = at(2_000_000_000);
        let ticket = issue(4, 9, 7, now, "secret").unwrap();
        assert_eq!(
            verify(&ticket, 4, now, "secret"),
            Some(Holder {
                user_id: 9,
                session_id: 7,
                issued_at: now.timestamp(),
            })
        );
        assert_eq!(verify(&ticket, 5, now, "secret"), None);
        assert_eq!(verify(&ticket, 4, now + TICKET_TTL, "secret"), None);
        assert_eq!(verify(&ticket, 4, now, "other"), None);
    }

    #[test]
    fn an_access_token_is_no_ticket() {
        let now = at(2_000_000_000);
        let token =
            crate::utils::jwt::sign_access_token(9, 1, "u", vec![], vec![], now, "secret").unwrap();
        assert_eq!(verify(&token, 4, now, "secret"), None);
        let ticket = issue(4, 9, 1, now, "secret").unwrap();
        assert!(crate::utils::jwt::verify(&ticket, "secret", now).is_err());
    }
}
