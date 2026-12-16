//! Signing a device in (RFC 8628): the pacing of the poll that waits for a
//! person to authorize a code in the browser, shared by every tool that signs
//! in that way.

use std::time::{Duration, Instant};

use crate::api::auth::DeviceCodeResponse;
use crate::backoff;
use crate::client::PollResponse;

/// RFC 8628 3.2: the interval to use when the server gives none.
const DEFAULT_INTERVAL: Duration = Duration::from_secs(5);
/// Longest wait between polls while the server cannot be reached.
const MAX_INTERVAL: Duration = Duration::from_secs(60);
/// RFC 8628 3.5: each `slow_down` raises the interval by five seconds for
/// every later poll.
const SLOW_DOWN_STEP: Duration = Duration::from_secs(5);

/// Pacing of one device-code poll loop: how long to wait before each poll
/// of `POST /auth/device-token`, and what each answer means.
pub struct DevicePoll {
    interval: Duration,
    deadline: Instant,
    /// Consecutive polls that could not reach the server.
    network_errors: u32,
}

/// What one poll's answer means for the loop.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Not authorized yet: poll again after [`DevicePoll::next_wait`].
    Continue,
    /// Authorized: the access token.
    Authorized(String),
    /// The code expired before anyone authorized it.
    Expired,
    /// The person refused it.
    Denied,
    /// An answer RFC 8628 does not define.
    Unexpected(String),
}

impl DevicePoll {
    pub fn new(code: &DeviceCodeResponse, now: Instant) -> Self {
        let interval = match code.interval {
            0 => DEFAULT_INTERVAL,
            secs => Duration::from_secs(secs),
        };
        Self {
            interval,
            deadline: now + Duration::from_secs(code.expires_in),
            network_errors: 0,
        }
    }

    /// How long to wait before the next poll, or `None` once the code has
    /// expired.
    pub fn next_wait(&self, now: Instant) -> Option<Duration> {
        let wait = match self.network_errors {
            0 => self.interval,
            n => backoff::exponential(self.interval, n, MAX_INTERVAL.max(self.interval)),
        };
        (now + wait <= self.deadline).then_some(wait)
    }

    /// RFC 8628 3.5: back off exponentially while the server cannot be reached.
    pub fn on_network_error(&mut self) {
        self.network_errors += 1;
    }

    pub fn on_response(&mut self, response: PollResponse) -> Step {
        self.network_errors = 0;
        if let Some(token) = response.token {
            return Step::Authorized(token);
        }
        match response.error.as_deref() {
            Some("authorization_pending") => Step::Continue,
            Some("slow_down") => {
                self.interval += SLOW_DOWN_STEP;
                Step::Continue
            }
            Some("expired_token") => Step::Expired,
            Some("access_denied") => Step::Denied,
            other => Step::Unexpected(other.unwrap_or("no token and no error").to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn code(interval: u64, expires_in: u64) -> DeviceCodeResponse {
        DeviceCodeResponse {
            device_code: "d".into(),
            user_code: "U".into(),
            verification_url: "http://x/auth/device".into(),
            expires_in,
            interval,
        }
    }

    fn error(e: &str) -> PollResponse {
        PollResponse {
            error: Some(e.into()),
            token: None,
        }
    }

    #[test]
    fn slow_down_raises_the_interval_for_every_later_poll() {
        let t = Instant::now();
        let mut poll = DevicePoll::new(&code(5, 900), t);
        assert_eq!(poll.on_response(error("slow_down")), Step::Continue);
        assert_eq!(poll.next_wait(t), Some(Duration::from_secs(10)));
        assert_eq!(
            poll.on_response(error("authorization_pending")),
            Step::Continue
        );
        assert_eq!(poll.next_wait(t), Some(Duration::from_secs(10)));
        poll.on_response(error("slow_down"));
        assert_eq!(poll.next_wait(t), Some(Duration::from_secs(15)));
    }

    #[test]
    fn a_zero_interval_polls_at_the_default_until_the_code_expires() {
        let t = Instant::now();
        let poll = DevicePoll::new(&code(0, 12), t);
        assert_eq!(poll.next_wait(t), Some(DEFAULT_INTERVAL));
        assert_eq!(
            poll.next_wait(t + Duration::from_secs(7)),
            Some(DEFAULT_INTERVAL)
        );
        assert_eq!(poll.next_wait(t + Duration::from_millis(7001)), None);
    }

    #[test]
    fn network_errors_back_off_until_the_server_answers() {
        let t = Instant::now();
        let mut poll = DevicePoll::new(&code(5, 900), t);
        poll.on_network_error();
        assert_eq!(poll.next_wait(t), Some(Duration::from_secs(10)));
        poll.on_network_error();
        assert_eq!(poll.next_wait(t), Some(Duration::from_secs(20)));
        poll.on_response(error("authorization_pending"));
        assert_eq!(poll.next_wait(t), Some(Duration::from_secs(5)));
    }

    #[test]
    fn terminal_responses_end_the_loop() {
        let mut poll = DevicePoll::new(&code(5, 900), Instant::now());
        let token = PollResponse {
            error: None,
            token: Some("jwt".into()),
        };
        assert_eq!(poll.on_response(token), Step::Authorized("jwt".into()));
        assert_eq!(poll.on_response(error("expired_token")), Step::Expired);
        assert_eq!(poll.on_response(error("access_denied")), Step::Denied);
    }
}
