//! A contest's broadcast, held on the server: what is on air (`program`), what
//! the director has ready (`preview`), whether the overlays hold their frame,
//! and a log of every move. Overlays read the show with a broadcast key and
//! follow `studio.show`; a reloaded overlay or console picks up where the
//! show is. The show never holds contest data: overlays read that through the
//! contest plugin's own spectator routes, whatever the contest type.

pub mod answers;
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

    use crate::refusal::Refusal;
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
        ($name:ident(body) => $handler:path) => {
            #[plugin_fn]
            pub fn $name(input: String) -> FnResult<String> {
                run_api_handler(&input, |host, req| {
                    $handler(host, req, parse_body(req, Refusal::InvalidRequestBody)?)
                })
            }
        };
    }

    http_entry!(api_show => handlers::handle_show);
    http_entry!(api_preview(body) => handlers::handle_preview);
    http_entry!(api_take(body) => handlers::handle_take);
    http_entry!(api_undo(body) => handlers::handle_undo);
    http_entry!(api_hold(body) => handlers::handle_hold);
    http_entry!(api_pin(body) => handlers::handle_pin);
    http_entry!(api_auto_on(body) => handlers::handle_auto_on);
    http_entry!(api_auto_off(body) => handlers::handle_auto_off);
    http_entry!(api_auto_pause(body) => handlers::handle_auto_pause);
    http_entry!(api_log => handlers::handle_log);
    http_entry!(api_log_export => handlers::handle_log_export);
    http_entry!(api_crib => handlers::handle_crib);
    http_entry!(api_note(body) => handlers::handle_note);
    http_entry!(api_presets => handlers::handle_presets);
    http_entry!(api_save_presets(body) => handlers::handle_save_presets);
    http_entry!(api_feeds => handlers::handle_feeds);
    http_entry!(api_save_feeds(body) => handlers::handle_save_feeds);
    http_entry!(api_screens_while_held(body) => handlers::handle_screens_while_held);
    http_entry!(api_feed_token => handlers::handle_feed_token);
    http_entry!(api_post_suggestions => handlers::handle_post_suggestions);
    http_entry!(api_suggestions => handlers::handle_suggestions);
    http_entry!(api_relay_config => handlers::handle_relay_config);
    http_entry!(api_relay_auth(body) => handlers::handle_relay_auth);
    http_entry!(api_relay_report(body) => handlers::handle_relay_report);
    http_entry!(api_relay_feeds => handlers::handle_relay_feeds);
    http_entry!(api_relay_warm => handlers::handle_relay_warm);
    http_entry!(api_feeds_looking(body) => handlers::handle_feeds_looking);
    http_entry!(api_capture => handlers::handle_capture);
    http_entry!(api_capture_code => handlers::handle_capture_code);
    http_entry!(api_capture_revoke => handlers::handle_capture_revoke);
    http_entry!(api_capture_switch(body) => handlers::handle_capture_switch);
    http_entry!(api_capture_assign(body) => handlers::handle_capture_assign);
    http_entry!(api_capture_forget => handlers::handle_capture_forget);
    http_entry!(api_capture_confirm => handlers::handle_capture_confirm);
    http_entry!(api_capture_confirm_all(body) => handlers::handle_capture_confirm_all);
    http_entry!(api_capture_seats => handlers::handle_capture_seats);
    http_entry!(api_capture_enrol(body) => handlers::handle_capture_enrol);
    http_entry!(api_capture_beat(body) => handlers::handle_capture_beat);
    http_entry!(api_recording => handlers::handle_recording);
    http_entry!(api_save_recording(body) => handlers::handle_save_recording);
    http_entry!(api_delete_recordings => handlers::handle_delete_recordings);
    http_entry!(api_forget_recording_relay => handlers::handle_forget_recording_relay);
    http_entry!(api_recording_notice => handlers::handle_recording_notice);
    http_entry!(api_activity => handlers::handle_activity);
    http_entry!(api_playback => handlers::handle_playback);
    http_entry!(api_replay_token => handlers::handle_replay_token);
    http_entry!(api_replay_end(body) => handlers::handle_replay_end);
    http_entry!(api_slates => handlers::handle_slates);
    http_entry!(api_venue => handlers::handle_venue);
    http_entry!(api_save_venue(body) => handlers::handle_save_venue);
    http_entry!(api_pair_screen(body) => handlers::handle_pair_screen);
    http_entry!(api_update_screen(body) => handlers::handle_update_screen);
    http_entry!(api_forget_screen => handlers::handle_forget_screen);
    http_entry!(api_identify_screen => handlers::handle_identify_screen);
    http_entry!(api_clear_waiting => handlers::handle_clear_waiting);
    http_entry!(api_screen_hello(body) => handlers::handle_screen_hello);
    http_entry!(api_slate => handlers::handle_slate);
    http_entry!(api_create_slate(body) => handlers::handle_create_slate);
    http_entry!(api_save_slate(body) => handlers::handle_save_slate);
    http_entry!(api_delete_slate => handlers::handle_delete_slate);
    http_entry!(api_update_slate_on_air(body) => handlers::handle_update_slate_on_air);
    http_entry!(api_kit => handlers::handle_kit);
    http_entry!(api_floor => handlers::handle_floor);
    http_entry!(api_save_kit(body) => handlers::handle_save_kit);
    http_entry!(api_danmaku => handlers::handle_danmaku);
    http_entry!(api_save_danmaku(body) => handlers::handle_save_danmaku);
    http_entry!(api_danmaku_token => handlers::handle_danmaku_token);
    http_entry!(api_danmaku_preview(body) => handlers::handle_danmaku_preview);
    http_entry!(api_danmaku_off(body) => handlers::handle_danmaku_off);
    http_entry!(api_danmaku_inbox => handlers::handle_danmaku_inbox);
}

#[cfg(test)]
mod tests {
    use crate::{
        capture, feeds, handlers, kit, presets, recording, relay, show, slate, suggestions, venue,
    };

    /// The routes the frontend does not call are the media relay's, the
    /// capture agents', the suggestions engine's and the danmaku agent's.
    #[test]
    fn the_frontend_contract_is_current() {
        broccoli_server_sdk::testing::Contract::new()
            .route("api_show", handlers::handle_show)
            .route_with_body("api_preview", handlers::handle_preview)
            .route_with_body("api_take", handlers::handle_take)
            .route_with_body("api_undo", handlers::handle_undo)
            .route_with_body("api_hold", handlers::handle_hold)
            .route_with_body("api_pin", handlers::handle_pin)
            .route_with_body("api_auto_on", handlers::handle_auto_on)
            .route_with_body("api_auto_off", handlers::handle_auto_off)
            .route_with_body("api_auto_pause", handlers::handle_auto_pause)
            .route("api_log", handlers::handle_log)
            .route("api_log_export", handlers::handle_log_export)
            .route("api_crib", handlers::handle_crib)
            .route_with_body("api_note", handlers::handle_note)
            .route("api_presets", handlers::handle_presets)
            .route_with_body("api_save_presets", handlers::handle_save_presets)
            .route("api_feeds", handlers::handle_feeds)
            .route_with_body("api_save_feeds", handlers::handle_save_feeds)
            .route_with_body(
                "api_screens_while_held",
                handlers::handle_screens_while_held,
            )
            .route("api_feed_token", handlers::handle_feed_token)
            .not_for_the_frontend("api_post_suggestions")
            .route("api_suggestions", handlers::handle_suggestions)
            .not_for_the_frontend("api_relay_config")
            .not_for_the_frontend("api_relay_auth")
            .not_for_the_frontend("api_relay_report")
            .route("api_relay_feeds", handlers::handle_relay_feeds)
            .not_for_the_frontend("api_relay_warm")
            .route_with_body("api_feeds_looking", handlers::handle_feeds_looking)
            .route("api_capture", handlers::handle_capture)
            .route("api_capture_code", handlers::handle_capture_code)
            .route("api_capture_revoke", handlers::handle_capture_revoke)
            .route_with_body("api_capture_switch", handlers::handle_capture_switch)
            .route_with_body("api_capture_assign", handlers::handle_capture_assign)
            .route("api_capture_forget", handlers::handle_capture_forget)
            .route("api_capture_confirm", handlers::handle_capture_confirm)
            .route_with_body(
                "api_capture_confirm_all",
                handlers::handle_capture_confirm_all,
            )
            .route("api_capture_seats", handlers::handle_capture_seats)
            .not_for_the_frontend("api_capture_enrol")
            .not_for_the_frontend("api_capture_beat")
            .route("api_recording", handlers::handle_recording)
            .route_with_body("api_save_recording", handlers::handle_save_recording)
            .route("api_delete_recordings", handlers::handle_delete_recordings)
            .route(
                "api_forget_recording_relay",
                handlers::handle_forget_recording_relay,
            )
            .route("api_recording_notice", handlers::handle_recording_notice)
            .route("api_activity", handlers::handle_activity)
            .route("api_playback", handlers::handle_playback)
            .route("api_replay_token", handlers::handle_replay_token)
            .route_with_body("api_replay_end", handlers::handle_replay_end)
            .route("api_slates", handlers::handle_slates)
            .route("api_venue", handlers::handle_venue)
            .route_with_body("api_save_venue", handlers::handle_save_venue)
            .route_with_body("api_pair_screen", handlers::handle_pair_screen)
            .route_with_body("api_update_screen", handlers::handle_update_screen)
            .route("api_forget_screen", handlers::handle_forget_screen)
            .route("api_identify_screen", handlers::handle_identify_screen)
            .route("api_clear_waiting", handlers::handle_clear_waiting)
            .route_with_body("api_screen_hello", handlers::handle_screen_hello)
            .route("api_slate", handlers::handle_slate)
            .route_with_body("api_create_slate", handlers::handle_create_slate)
            .route_with_body("api_save_slate", handlers::handle_save_slate)
            .route("api_delete_slate", handlers::handle_delete_slate)
            .route_with_body(
                "api_update_slate_on_air",
                handlers::handle_update_slate_on_air,
            )
            .route("api_kit", handlers::handle_kit)
            .route("api_floor", handlers::handle_floor)
            .route_with_body("api_save_kit", handlers::handle_save_kit)
            .route("api_danmaku", handlers::handle_danmaku)
            .route_with_body("api_save_danmaku", handlers::handle_save_danmaku)
            .route("api_danmaku_token", handlers::handle_danmaku_token)
            .route_with_body("api_danmaku_preview", handlers::handle_danmaku_preview)
            .route_with_body("api_danmaku_off", handlers::handle_danmaku_off)
            .not_for_the_frontend("api_danmaku_inbox")
            .limit("BLOCKS_MAX", slate::BLOCKS_MAX)
            .limit("SIDE_MIN", slate::SIDE_MIN as usize)
            .limit("SLATE_NAME_MAX", slate::NAME_MAX)
            .limit("SLATE_TEXT_MAX", slate::TEXT_MAX)
            .limit("SLATE_URL_MAX", slate::URL_MAX)
            .limit("SPONSORS_MAX", kit::SPONSORS_MAX)
            .limit("PRESET_LINE_MAX", presets::LINE_MAX)
            .limit("NOTICE_MAX", presets::NOTICE_MAX)
            .limit("RELAY_URL_MAX", feeds::RELAY_URL_MAX)
            .limit("RELAY_QUIET_SECS", relay::RELAY_QUIET_SECS as usize)
            .limit("MACHINE_SILENT_SECS", capture::SILENT_SECS as usize)
            .limit(
                "CAPTURE_AFTER_END_MINUTES",
                (recording::MARGIN_SECS / 60) as usize,
            )
            .limit("RETENTION_MAX_DAYS", recording::RETENTION_MAX_DAYS as usize)
            .limit(
                "REPLAY_KEEP_MINUTES",
                recording::REPLAY_KEEP_MINUTES as usize,
            )
            .limit("REPLAY_BEFORE_MS", show::REPLAY_BEFORE_MS as usize)
            .limit("REPLAY_AFTER_MS", show::REPLAY_AFTER_MS as usize)
            .limit("REPLAY_READY_MS", show::REPLAY_READY_MS as usize)
            .limit("REPLAY_SLACK_MS", show::REPLAY_SLACK_MS as usize)
            .limit("SUGGESTIONS_SERVED", broccoli_studio_engine::SERVED)
            .limit("SUGGESTIONS_STALE_MS", suggestions::STALE_MS as usize)
            .limit("MANUAL_QUIET_MS", show::MANUAL_QUIET_MS as usize)
            .limit("SCREEN_NAME_MAX", venue::NAME_MAX)
            .limit("SCREENS_WAITING_MAX", venue::WAITING_MAX as usize)
            .check();
    }
}
