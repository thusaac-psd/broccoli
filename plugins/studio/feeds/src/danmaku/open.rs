//! The live open platform's HTTP API (`live-open.biliapi.com`), as a
//! developer app calls it: start an interactive session on the room a
//! streamer's 身份码 names, keep it alive, and end it. Every request is
//! signed: the six `x-bili-` headers, sorted by name, each as `name:value`
//! on its own line, keyed by the app's access key secret with HMAC-SHA256,
//! the lowercase hex in `Authorization`.

use std::time::Duration;

use anyhow::Context;
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha2::Sha256;

/// Where the platform answers.
pub const DEFAULT_HOST: &str = "https://live-open.biliapi.com";

/// How often a session is kept alive, over HTTP and over its long
/// connection: the platform ends a session it has not heard from in 60
/// seconds.
pub const BEAT_EVERY: Duration = Duration::from_secs(20);

/// What a request is signed with.
#[derive(Clone)]
pub struct App {
    pub app_id: i64,
    pub access_key_id: String,
    pub access_key_secret: String,
}

/// The six signed headers of a request whose body is `body`, sent at
/// `timestamp` (Unix seconds) with `nonce`, and its `Authorization`.
pub fn signed_headers(
    app: &App,
    body: &str,
    timestamp: i64,
    nonce: &str,
) -> (Vec<(&'static str, String)>, String) {
    let mut headers = vec![
        ("x-bili-accesskeyid", app.access_key_id.clone()),
        (
            "x-bili-content-md5",
            hex::encode(Md5::digest(body.as_bytes())),
        ),
        ("x-bili-signature-method", "HMAC-SHA256".to_string()),
        ("x-bili-signature-nonce", nonce.to_string()),
        ("x-bili-signature-version", "1.0".to_string()),
        ("x-bili-timestamp", timestamp.to_string()),
    ];
    headers.sort_by(|a, b| a.0.cmp(b.0));
    let text = headers
        .iter()
        .map(|(name, value)| format!("{name}:{value}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut mac = Hmac::<Sha256>::new_from_slice(app.access_key_secret.as_bytes())
        .expect("HMAC takes a key of any length");
    mac.update(text.as_bytes());
    (headers, hex::encode(mac.finalize().into_bytes()))
}

/// The platform refused a call, with its code and message: the 身份码 is
/// wrong, the app may not use the room, the session ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub code: i64,
    pub message: String,
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bilibili refused it ({}): {}", self.code, self.message)
    }
}

impl std::error::Error for Refused {}

impl Refused {
    /// Says the 身份码 is wrong or no longer the streamer's: what only a new
    /// one fixes.
    pub fn bad_code(&self) -> bool {
        self.code == 7007 || self.code == 7008
    }

    /// Says the request's time is too far from Bilibili's.
    pub fn bad_clock(&self) -> bool {
        self.code == 4003
    }

    /// Says the request's signature or keys are wrong.
    pub fn bad_keys(&self) -> bool {
        (4000..=4012).contains(&self.code) || (127_000..=127_023).contains(&self.code)
    }
}

#[derive(Deserialize)]
struct Answer {
    code: i64,
    #[serde(default)]
    message: String,
    #[serde(default)]
    data: serde_json::Value,
}

/// What starting a session answers.
#[derive(Debug, Clone, Deserialize)]
pub struct Started {
    pub game_info: GameInfo,
    pub websocket_info: WebsocketInfo,
    #[serde(default)]
    pub anchor_info: Option<AnchorInfo>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GameInfo {
    pub game_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct WebsocketInfo {
    pub auth_body: String,
    pub wss_link: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AnchorInfo {
    #[serde(default)]
    pub room_id: i64,
    #[serde(default)]
    pub uname: String,
}

/// The platform, called as `app`.
#[derive(Clone)]
pub struct OpenPlatform {
    client: reqwest::Client,
    host: String,
    app: App,
}

impl OpenPlatform {
    pub fn new(client: reqwest::Client, host: &str, app: App) -> Self {
        Self {
            client,
            host: host.trim_end_matches('/').to_string(),
            app,
        }
    }

    async fn call<T: DeserializeOwned>(
        &self,
        path: &str,
        body: serde_json::Value,
    ) -> anyhow::Result<T> {
        let body = body.to_string();
        let nonce = format!("{:032x}", rand::random::<u128>());
        // Bilibili checks each request's time against its own clock, which
        // no Broccoli node shares; the streaming machine reaches the
        // internet, so it keeps internet time.
        #[allow(clippy::disallowed_methods)]
        let timestamp = chrono::Utc::now().timestamp();
        let (headers, authorization) = signed_headers(&self.app, &body, timestamp, &nonce);
        let mut request = self
            .client
            .post(format!("{}{path}", self.host))
            .header("Accept", "application/json")
            .header("Content-Type", "application/json")
            .header("Authorization", authorization)
            .timeout(Duration::from_secs(10))
            .body(body);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let res = request
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("reaching Bilibili: {}", e.without_url()))?;
        let status = res.status();
        let answer: Answer = res
            .json()
            .await
            .with_context(|| format!("Bilibili's answer to {path} ({status})"))?;
        if answer.code != 0 {
            return Err(Refused {
                code: answer.code,
                message: answer.message,
            }
            .into());
        }
        serde_json::from_value(answer.data).with_context(|| format!("Bilibili's answer to {path}"))
    }

    /// Starts a session on the room the streamer's `code` names.
    pub async fn start(&self, code: &str) -> anyhow::Result<Started> {
        self.call(
            "/v2/app/start",
            serde_json::json!({ "code": code, "app_id": self.app.app_id }),
        )
        .await
    }

    /// Keeps session `game_id` alive.
    pub async fn heartbeat(&self, game_id: &str) -> anyhow::Result<()> {
        self.call::<serde_json::Value>(
            "/v2/app/heartbeat",
            serde_json::json!({ "game_id": game_id }),
        )
        .await
        .map(drop)
    }

    /// Ends session `game_id`, so the room takes a new one at once.
    pub async fn end(&self, game_id: &str) -> anyhow::Result<()> {
        self.call::<serde_json::Value>(
            "/v2/app/end",
            serde_json::json!({ "game_id": game_id, "app_id": self.app.app_id }),
        )
        .await
        .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_signs_its_six_headers_in_name_order() {
        let app = App {
            app_id: 1,
            access_key_id: "id".into(),
            access_key_secret: "secret".into(),
        };
        let (headers, authorization) = signed_headers(&app, "{}", 1_624_594_467, "n");
        let names: Vec<_> = headers.iter().map(|(name, _)| *name).collect();
        assert_eq!(
            names,
            [
                "x-bili-accesskeyid",
                "x-bili-content-md5",
                "x-bili-signature-method",
                "x-bili-signature-nonce",
                "x-bili-signature-version",
                "x-bili-timestamp"
            ]
        );
        assert_eq!(
            headers[1].1, "99914b932bd37a50b983c5e7c90ae93b",
            "md5 of {{}}"
        );
        // HMAC-SHA256 of the six lines under "secret", worked out apart.
        assert_eq!(
            authorization,
            "1ee3781f43cb06d91f48162d099319c4af9aafc4e7bc71fc68adf313654b3ea9"
        );
    }

    #[test]
    fn a_refusal_says_whether_the_code_or_the_keys_are_wrong() {
        let refused = |code| Refused {
            code,
            message: String::new(),
        };
        assert!(refused(7007).bad_code());
        assert!(refused(4002).bad_keys());
        assert!(!refused(7002).bad_code() && !refused(7002).bad_keys());
    }
}
