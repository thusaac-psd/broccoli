//! A contest's broadcast, held on the server: what is on air (`program`), what
//! the director has ready (`preview`), whether the overlays hold their frame,
//! and a log of every move. Overlays read the show with a broadcast key and
//! follow `studio.show`; a reloaded overlay or console picks up where the
//! show is. The show never holds contest data: overlays read that through the
//! contest plugin's own spectator routes, whatever the contest type.

pub mod auto;
pub mod capture;
pub mod crib;
pub mod danmaku;
pub mod feeds;
pub mod floor;
pub mod handlers;
pub mod kit;
pub mod kits;
pub mod presets;
pub mod recording;
pub mod refusal;
pub mod relay;
pub mod schema;
pub mod show;
pub mod slate;
pub mod slates;
pub mod store;
pub mod suggestions;
pub mod venue;
pub mod venues;
pub mod warm;

#[cfg(target_arch = "wasm32")]
mod entry {
    use broccoli_server_sdk::prelude::*;
    use extism_pdk::{FnResult, plugin_fn};

    use crate::{handlers, schema};

    #[plugin_fn]
    pub fn init() -> FnResult<String> {
        let host = Host::new();
        schema::create_tables(&host)?;
        Ok("ok".into())
    }

    macro_rules! http_entry {
        ($name:ident => $handler:path) => {
            #[plugin_fn]
            pub fn $name(input: String) -> FnResult<String> {
                run_api_handler(&input, $handler)
            }
        };
    }

    http_entry!(api_show => handlers::handle_show);
    http_entry!(api_preview => handlers::handle_preview);
    http_entry!(api_take => handlers::handle_take);
    http_entry!(api_undo => handlers::handle_undo);
    http_entry!(api_hold => handlers::handle_hold);
    http_entry!(api_pin => handlers::handle_pin);
    http_entry!(api_auto_on => handlers::handle_auto_on);
    http_entry!(api_auto_off => handlers::handle_auto_off);
    http_entry!(api_auto_pause => handlers::handle_auto_pause);
    http_entry!(api_log => handlers::handle_log);
    http_entry!(api_log_export => handlers::handle_log_export);
    http_entry!(api_crib => handlers::handle_crib);
    http_entry!(api_note => handlers::handle_note);
    http_entry!(api_presets => handlers::handle_presets);
    http_entry!(api_save_presets => handlers::handle_save_presets);
    http_entry!(api_feeds => handlers::handle_feeds);
    http_entry!(api_save_feeds => handlers::handle_save_feeds);
    http_entry!(api_screens_while_held => handlers::handle_screens_while_held);
    http_entry!(api_feed_token => handlers::handle_feed_token);
    http_entry!(api_post_suggestions => handlers::handle_post_suggestions);
    http_entry!(api_suggestions => handlers::handle_suggestions);
    http_entry!(api_relay_config => handlers::handle_relay_config);
    http_entry!(api_relay_auth => handlers::handle_relay_auth);
    http_entry!(api_relay_report => handlers::handle_relay_report);
    http_entry!(api_relay_feeds => handlers::handle_relay_feeds);
    http_entry!(api_relay_warm => handlers::handle_relay_warm);
    http_entry!(api_feeds_looking => handlers::handle_feeds_looking);
    http_entry!(api_capture => handlers::handle_capture);
    http_entry!(api_capture_code => handlers::handle_capture_code);
    http_entry!(api_capture_revoke => handlers::handle_capture_revoke);
    http_entry!(api_capture_switch => handlers::handle_capture_switch);
    http_entry!(api_capture_assign => handlers::handle_capture_assign);
    http_entry!(api_capture_forget => handlers::handle_capture_forget);
    http_entry!(api_capture_confirm => handlers::handle_capture_confirm);
    http_entry!(api_capture_seats => handlers::handle_capture_seats);
    http_entry!(api_capture_enrol => handlers::handle_capture_enrol);
    http_entry!(api_capture_beat => handlers::handle_capture_beat);
    http_entry!(api_recording => handlers::handle_recording);
    http_entry!(api_save_recording => handlers::handle_save_recording);
    http_entry!(api_delete_recordings => handlers::handle_delete_recordings);
    http_entry!(api_recording_notice => handlers::handle_recording_notice);
    http_entry!(api_activity => handlers::handle_activity);
    http_entry!(api_playback => handlers::handle_playback);
    http_entry!(api_replay_token => handlers::handle_replay_token);
    http_entry!(api_replay_end => handlers::handle_replay_end);
    http_entry!(api_slates => handlers::handle_slates);
    http_entry!(api_venue => handlers::handle_venue);
    http_entry!(api_save_venue => handlers::handle_save_venue);
    http_entry!(api_pair_screen => handlers::handle_pair_screen);
    http_entry!(api_update_screen => handlers::handle_update_screen);
    http_entry!(api_forget_screen => handlers::handle_forget_screen);
    http_entry!(api_identify_screen => handlers::handle_identify_screen);
    http_entry!(api_clear_waiting => handlers::handle_clear_waiting);
    http_entry!(api_screen_hello => handlers::handle_screen_hello);
    http_entry!(api_slate => handlers::handle_slate);
    http_entry!(api_create_slate => handlers::handle_create_slate);
    http_entry!(api_save_slate => handlers::handle_save_slate);
    http_entry!(api_delete_slate => handlers::handle_delete_slate);
    http_entry!(api_update_slate_on_air => handlers::handle_update_slate_on_air);
    http_entry!(api_kit => handlers::handle_kit);
    http_entry!(api_floor => handlers::handle_floor);
    http_entry!(api_save_kit => handlers::handle_save_kit);
    http_entry!(api_danmaku => handlers::handle_danmaku);
    http_entry!(api_save_danmaku => handlers::handle_save_danmaku);
    http_entry!(api_danmaku_token => handlers::handle_danmaku_token);
    http_entry!(api_danmaku_preview => handlers::handle_danmaku_preview);
    http_entry!(api_danmaku_off => handlers::handle_danmaku_off);
    http_entry!(api_danmaku_inbox => handlers::handle_danmaku_inbox);
}
