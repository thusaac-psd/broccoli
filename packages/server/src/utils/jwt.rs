use anyhow::Result;
use chrono::{DateTime, Duration, Utc};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};

use crate::utils::hash::generate_random_string;

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub jti: String,
    pub sub: String,
    pub uid: i32,
    /// The sign-in session (`entity::auth_session`) the token belongs to.
    pub sid: i64,
    pub roles: Vec<String>,
    pub permissions: Vec<String>,
    pub exp: u64,
    /// Issued-at (unix seconds), compared against the user's
    /// `credentials_changed_at` by `extractors::auth::fresh_user`.
    pub iat: u64,
}

/// How long an access token is valid on average: each session's tokens live
/// their own [`access_token_ttl`], within a fifth of it either side.
const ACCESS_TOKEN_TTL_MEAN_SECS: i64 = 5 * 60;

/// The longest an access token is valid. A read checks the token without a
/// database lookup, so a token that a credential change (password, roles,
/// deactivation) or a logout has ended still reads for at most this long. Every mutating
/// request checks it against the database (`extractors::auth::AuthUser`) and
/// refuses it at once.
pub const ACCESS_TOKEN_TTL: Duration = Duration::seconds(ACCESS_TOKEN_TTL_MEAN_SECS * 6 / 5);

/// How long the access tokens of session `session_id` are valid: the same
/// at every renewal, and spread evenly over a fifth either side of five
/// minutes across sessions. Contestants sign in within the same minutes
/// before a contest, and their clients renew as their tokens expire: were
/// every token as long-lived, every renewal of the contest would arrive in
/// that one minute.
pub fn access_token_ttl(session_id: i64) -> Duration {
    // splitmix64: consecutive session ids land far apart.
    let mut z = (session_id as u64).wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    let spread = ACCESS_TOKEN_TTL_MEAN_SECS * 2 / 5;
    Duration::seconds(ACCESS_TOKEN_TTL_MEAN_SECS * 4 / 5 + (z % (spread as u64 + 1)) as i64)
}

/// Sign an access token for session `session_id`, valid for its
/// [`access_token_ttl`] from `issued_at`.
///
/// `issued_at` is the database clock (see `services::auth_tokens`), which is
/// also the platform clock every replica verifies `exp` against, and the
/// clock that stamps `user.credentials_changed_at`, which freshness compares
/// `iat` with.
pub fn sign_access_token(
    user_id: i32,
    session_id: i64,
    username: &str,
    roles: Vec<String>,
    permissions: Vec<String>,
    issued_at: DateTime<Utc>,
    secret: &str,
) -> Result<String> {
    let expiration = (issued_at + access_token_ttl(session_id)).timestamp();

    let claims = Claims {
        jti: generate_random_string(),
        sub: username.to_owned(),
        uid: user_id,
        sid: session_id,
        roles,
        permissions,
        exp: expiration.max(0) as u64,
        iat: issued_at.timestamp().max(0) as u64,
    };

    let token = encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )?;

    Ok(token)
}

/// How far past `now` a token's `iat` may lie. Every replica signs and
/// verifies with the platform clock, so a later `iat` comes only from a key
/// holder minting tokens dated in the future, which would otherwise outlive
/// every credential change made before that date (freshness compares `iat`
/// with `credentials_changed_at`).
pub const IAT_LEEWAY_SECS: i64 = 30;

/// Verify `token`'s signature, that it has not expired at `now`, the platform
/// clock, and that it was not issued after `now` (plus [`IAT_LEEWAY_SECS`]).
/// The library's own expiry check reads this host's clock, so it is off and
/// `exp` is compared here.
pub fn verify(token: &str, secret: &str, now: DateTime<Utc>) -> Result<Claims> {
    let mut validation = Validation::default();
    validation.validate_exp = false;
    let claims = decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )?
    .claims;
    anyhow::ensure!(
        (claims.exp as i64) > now.timestamp(),
        "access token expired"
    );
    anyhow::ensure!(
        (claims.iat as i64) <= now.timestamp() + IAT_LEEWAY_SECS,
        "access token issued in the future"
    );
    Ok(claims)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(secs, 0).unwrap()
    }

    #[test]
    fn expiry_is_judged_against_the_given_platform_time_not_this_host_clock() {
        // Issued in 2001, far from this host's clock in either direction.
        let issued = at(1_000_000_000);
        let token = sign_access_token(1, 1, "u", vec![], vec![], issued, "secret").unwrap();
        let lifetime = access_token_ttl(1);
        let claims = verify(&token, "secret", issued + lifetime - Duration::seconds(1)).unwrap();
        assert_eq!(claims.iat, issued.timestamp() as u64);
        assert!(verify(&token, "secret", issued + lifetime).is_err());
    }

    #[test]
    fn a_token_signed_with_another_secret_is_rejected() {
        let issued = at(1_000_000_000);
        let token = sign_access_token(1, 1, "u", vec![], vec![], issued, "secret").unwrap();
        assert!(verify(&token, "other", issued).is_err());
    }

    #[test]
    fn a_token_issued_in_the_future_is_rejected() {
        let now = at(1_000_000_000);
        let token =
            |issued| sign_access_token(1, 1, "u", vec![], vec![], issued, "secret").unwrap();
        let near = token(now + Duration::seconds(IAT_LEEWAY_SECS));
        assert!(verify(&near, "secret", now).is_ok());
        let ahead = token(now + Duration::seconds(IAT_LEEWAY_SECS + 1));
        assert!(verify(&ahead, "secret", now).is_err());
    }

    /// Sessions that sign in together do not expire together: each session's
    /// tokens live its own share of a fifth either side of five minutes, the
    /// same at every renewal, so a contest whose contestants sign in in the
    /// same minute renews them over two minutes instead of in one wave.
    #[test]
    fn sessions_signed_in_together_expire_over_a_fifth_either_side_of_five_minutes() {
        let lifetime = |session_id: i64, issued: DateTime<Utc>| {
            let token =
                sign_access_token(1, session_id, "u", vec![], vec![], issued, "secret").unwrap();
            let claims = verify(&token, "secret", issued).unwrap();
            claims.exp as i64 - claims.iat as i64
        };
        let issued = at(1_000_000_000);
        let lifetimes: Vec<i64> = (1..=1000).map(|sid| lifetime(sid, issued)).collect();
        assert!(
            lifetimes.iter().all(|l| (240..=360).contains(l)),
            "within a fifth of five minutes"
        );
        let shorter = lifetimes.iter().filter(|&&l| l < 300).count();
        assert!(
            (400..=600).contains(&shorter),
            "spread evenly either side: {shorter} of 1000 below five minutes"
        );
        assert!(lifetimes.iter().min() <= Some(&245) && lifetimes.iter().max() >= Some(&355));
        for sid in [1, 7, 4242] {
            assert_eq!(
                lifetime(sid, issued),
                lifetime(sid, issued + Duration::hours(3)),
                "a session's tokens all live as long"
            );
        }
    }
}
