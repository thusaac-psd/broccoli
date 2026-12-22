//! `broccoli-feeds`: the native side of studio's team feeds.
//!
//! [`relay`] runs the media relay for one contest. It fetches its MediaMTX
//! config from studio, runs MediaMTX and restarts it when it exits. Every
//! 2 seconds it reports the feeds to studio and its own health to
//! Broccoli. [`capture`] runs on each contestant machine and sends its
//! team's screen and webcam to the relay, from the inputs [`devices`]
//! finds, and [`notice`] tells the contestant at their desktop that capture
//! is on. [`replay`] keeps the webcam's last minutes on that machine for
//! replays. [`clics`] serves a contest to ICPC tools as the CLICS Contest API,
//! from the same board and run feeds the overlays read. [`director`] runs
//! studio's broadcast engine on those feeds and posts its suggestions,
//! inside the relay or on its own. [`install`] makes
//! each a systemd service, so it starts at boot. [`operations`] tells
//! Broccoli how each stands.

pub mod activity;
pub mod capture;
pub mod clics;
pub mod danmaku;
pub mod devices;
pub mod director;
pub mod gate;
pub mod hub;
#[cfg(target_os = "linux")]
pub mod install;
pub mod notice;
pub mod operations;
pub mod pace;
pub mod paths;
pub mod recording;
pub mod relay;
pub mod replay;
pub mod shutdown;
