//! `broccoli-feeds`: the native side of studio's team feeds.
//!
//! [`relay`] runs the media relay for one contest. It fetches its MediaMTX
//! config from studio, runs MediaMTX and restarts it when it exits. Every
//! 2 seconds it reports the feeds to studio and its own health to
//! Broccoli. [`install`] makes it a systemd service, so it starts at boot.

#[cfg(target_os = "linux")]
pub mod install;
pub mod relay;
