use axum::http::{HeaderValue, header};
use tower_http::set_header::SetResponseHeaderLayer;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::extractors::body_limit::WithBodyLimit;
use crate::handlers;
use crate::state::AppState;

pub fn routes(settings: super::RouteSettings) -> OpenApiRouter<AppState> {
    let submission_max_size = settings.submission_max_size;

    OpenApiRouter::new()
        .routes(routes!(handlers::meta::get_version))
        .routes(routes!(handlers::health::get_health))
        .routes(routes!(handlers::system::list_staff_alerts))
        .routes(routes!(handlers::live::stream_events))
        .nest("/auth", auth_routes())
        .nest("/users", user_routes())
        .nest("/roles", role_routes())
        .nest("/admin", admin_routes())
        .nest("/plugins", plugin_routes())
        .nest("/p", proxy_routes())
        .nest("/i18n", i18n_routes())
        .nest("/config/upload", config_upload_routes())
        .nest("/problems", problem_routes(submission_max_size))
        .nest("/problem-packages", problem_package_routes())
        .nest("/contests", contest_routes(submission_max_size))
        .nest("/submissions", submission_routes())
        .nest("/code-runs", code_run_routes())
        .nest("/dlq", dlq_routes())
        .nest("/archives", archive_routes())
        .nest("/import-jobs", import_job_routes())
        .nest("/telemetry", telemetry_routes())
        .nest("/search", search_routes())
}

fn archive_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            handlers::archive::list_archives,
            handlers::archive::create_archive
        ))
        .routes(routes!(handlers::archive::delete_archive))
        .routes(routes!(handlers::archive::create_archive_download))
        .routes(routes!(handlers::archive::download_archive))
}

fn import_job_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(handlers::import_job::get_import_job))
}

fn search_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(handlers::search::get_search_index))
}

fn telemetry_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::telemetry::report_error))
        .routes(routes!(handlers::telemetry::report_vitals))
        .body_limit(handlers::telemetry::telemetry_body_limit())
        .merge(
            OpenApiRouter::new()
                .routes(routes!(handlers::telemetry::report_client_issue))
                .body_limit(handlers::telemetry::ISSUE_BODY_LIMIT_BYTES),
        )
}

fn auth_routes() -> OpenApiRouter<AppState> {
    // Every auth response is session material (tokens, refresh cookies, the
    // caller's identity): mark the whole group `no-store` so neither browsers,
    // intermediaries nor the idempotency cache ever persist it.
    OpenApiRouter::new()
        .routes(routes!(handlers::auth::register))
        .routes(routes!(handlers::auth::get_registration_status))
        .routes(routes!(handlers::auth::login))
        .routes(routes!(handlers::auth::request_device_code))
        .routes(routes!(handlers::auth::refresh))
        .routes(routes!(handlers::auth::logout))
        .routes(routes!(handlers::auth::me))
        .routes(routes!(handlers::auth::authorize_device))
        .routes(routes!(handlers::auth::poll_device_token))
        .routes(routes!(handlers::auth::issue_cli_token))
        .routes(routes!(handlers::auth::cli_refresh))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
}

fn user_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::user::list_users))
        .routes(routes!(handlers::user::look_up_users))
        .routes(routes!(handlers::user::create_user))
        .routes(routes!(
            handlers::user::bulk_create_users,
            handlers::user::bulk_delete_users
        ))
        .routes(routes!(handlers::user::bulk_change_user_roles))
        .routes(routes!(handlers::user::get_user))
        .routes(routes!(handlers::user::delete_user))
        .routes(routes!(handlers::user::update_user))
        .routes(routes!(handlers::user::assign_role))
        .routes(routes!(handlers::user::revoke_role))
}

fn role_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::role::list_roles))
        .routes(routes!(handlers::role::list_role_permissions))
        .routes(routes!(handlers::role::grant_permission_to_role))
        .routes(routes!(handlers::role::revoke_permission_from_role))
}

fn admin_routes() -> OpenApiRouter<AppState> {
    let upload = OpenApiRouter::new()
        .routes(routes!(
            handlers::admin::upload_plugin,
            handlers::admin::get_plugin_upload_policy
        ))
        .routes(routes!(handlers::admin::inspect_plugin_archive))
        .body_limit(handlers::admin::upload_body_limit());

    OpenApiRouter::new()
        .routes(routes!(handlers::admin::list_all_plugins))
        .routes(routes!(handlers::admin::get_plugin_details))
        .routes(routes!(handlers::admin::enable_plugin))
        .routes(routes!(handlers::admin::disable_plugin))
        .routes(routes!(handlers::admin::get_plugin_dependents))
        .routes(routes!(handlers::admin::reload_plugin))
        .routes(routes!(handlers::admin::reload_all_plugins))
        .routes(routes!(handlers::admin::remove_plugin_upload))
        .routes(routes!(handlers::submission::admin_fan_out_submission))
        .routes(routes!(handlers::settings::set_registration_status))
        .routes(routes!(
            handlers::live::get_live_updates,
            handlers::live::set_live_updates,
        ))
        .merge(upload)
        .nest("/plugins/{id}/config", plugin_global_config_routes())
        .nest(
            "/plugins/{id}/enablement",
            plugin_global_enablement_routes(),
        )
        .nest("/system", system_routes())
        .routes(routes!(
            handlers::alert_channels::list_alert_channels,
            handlers::alert_channels::create_alert_channel,
        ))
        .routes(routes!(
            handlers::alert_channels::update_alert_channel,
            handlers::alert_channels::delete_alert_channel,
        ))
        .routes(routes!(handlers::alert_channels::test_alert_channel))
}

fn system_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::system::list_workers))
        .routes(routes!(handlers::system::list_fleet))
        .routes(routes!(handlers::system::list_queues))
        .routes(routes!(handlers::contest::list_watched_broadcast_sources))
        .routes(routes!(handlers::system::system_overview))
        .routes(routes!(handlers::system::place_judging_hold))
        .routes(routes!(handlers::system::release_judging_hold))
        .routes(routes!(handlers::system::forget_offline_worker))
        .routes(routes!(handlers::system::list_system_errors))
        .routes(routes!(handlers::system::list_judging_queue))
        .routes(routes!(handlers::system::read_node_logs))
        .routes(routes!(handlers::system::list_client_issues))
        .routes(routes!(handlers::system::resolve_client_issue))
        .routes(routes!(handlers::system::get_client_issue_screenshot))
}

fn plugin_global_config_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::plugin_config::list_plugin_global_config))
        .routes(routes!(
            handlers::plugin_config::get_plugin_global_config,
            handlers::plugin_config::upsert_plugin_global_config,
            handlers::plugin_config::delete_plugin_global_config,
        ))
        .body_limit(handlers::plugin_config::config_body_limit())
}

fn plugin_global_enablement_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(
        handlers::plugin_enablement::get_plugin_global_enablement,
        handlers::plugin_enablement::set_plugin_global_enablement,
    ))
}

fn problem_enablement_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(
        handlers::plugin_enablement::get_problem_enablement,
        handlers::plugin_enablement::set_problem_enablement,
    ))
}

fn contest_enablement_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(
        handlers::plugin_enablement::get_contest_enablement,
        handlers::plugin_enablement::set_contest_enablement,
    ))
}

fn contest_problem_enablement_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(
        handlers::plugin_enablement::get_contest_problem_enablement,
        handlers::plugin_enablement::set_contest_problem_enablement,
    ))
}

fn config_upload_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::config_upload::upload_config_blob))
        .body_limit(handlers::config_upload::config_upload_body_limit())
}

fn plugin_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::plugin::list_registries))
        .routes(routes!(handlers::plugin::list_active_plugins))
}

fn proxy_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(
        handlers::proxy::get_plugin_request,
        handlers::proxy::post_plugin_request,
        handlers::proxy::put_plugin_request,
        handlers::proxy::delete_plugin_request,
        handlers::proxy::patch_plugin_request,
        handlers::proxy::options_plugin_request,
        handlers::proxy::head_plugin_request,
        handlers::proxy::trace_plugin_request,
    ))
}

fn i18n_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::i18n::get_locales))
        .routes(routes!(handlers::i18n::get_translations))
}

fn problem_routes(submission_max_size: usize) -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            handlers::problem::list_problems,
            handlers::problem::create_problem,
        ))
        .routes(routes!(handlers::problem::bulk_delete_problems))
        .routes(routes!(
            handlers::problem::get_problem,
            handlers::problem::update_problem,
            handlers::problem::delete_problem,
        ))
        .routes(routes!(handlers::readiness::get_problem_readiness))
        .nest("/{id}/test-cases", test_case_routes())
        .nest("/{id}/attachments", attachment_routes())
        .nest("/{id}/additional-files", additional_file_routes())
        .nest("/{id}/config", problem_config_routes())
        .nest("/{id}/enablement", problem_enablement_routes())
        .nest(
            "/{id}/submissions",
            problem_submission_routes(submission_max_size),
        )
        .nest(
            "/{id}/code-runs",
            problem_code_run_routes(submission_max_size),
        )
}

fn problem_submission_routes(submission_max_size: usize) -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::submission::create_submission))
        .body_limit(handlers::submission::submission_body_limit(
            submission_max_size,
        ))
}

fn problem_package_routes() -> OpenApiRouter<AppState> {
    let read = OpenApiRouter::new()
        .routes(routes!(handlers::problem_package::list_package_formats))
        .routes(routes!(handlers::problem_package::preview_package))
        .routes(routes!(handlers::problem_package::import_package));

    let stage = OpenApiRouter::new()
        .routes(routes!(handlers::problem_package::stage_package))
        .body_limit(handlers::problem_package::stage_body_limit());

    read.merge(stage)
}

fn test_case_routes() -> OpenApiRouter<AppState> {
    let crud = OpenApiRouter::new()
        .routes(routes!(
            handlers::problem::list_test_cases,
            handlers::problem::create_test_case,
        ))
        .routes(routes!(handlers::problem::reorder_test_cases))
        .routes(routes!(
            handlers::problem::bulk_delete_test_cases,
            handlers::problem::bulk_update_test_cases,
        ))
        .routes(routes!(
            handlers::problem::get_test_case,
            handlers::problem::update_test_case,
            handlers::problem::delete_test_case,
        ))
        .body_limit(handlers::problem::test_case_body_limit());

    let upload = OpenApiRouter::new()
        .routes(routes!(handlers::problem::upload_test_cases))
        .body_limit(handlers::problem::upload_body_limit());

    crud.merge(upload)
}

fn attachment_routes() -> OpenApiRouter<AppState> {
    let read_delete = OpenApiRouter::new()
        .routes(routes!(handlers::attachment::list_attachments))
        .routes(routes!(
            handlers::attachment::download_attachment,
            handlers::attachment::delete_attachment,
        ));

    let upload = OpenApiRouter::new()
        .routes(routes!(handlers::attachment::upload_attachment))
        .body_limit(handlers::attachment::attachment_upload_body_limit());

    read_delete.merge(upload)
}

fn additional_file_routes() -> OpenApiRouter<AppState> {
    let read_delete = OpenApiRouter::new()
        .routes(routes!(handlers::additional_file::list_additional_files))
        .routes(routes!(
            handlers::additional_file::download_additional_file,
            handlers::additional_file::delete_additional_file,
        ));

    let upload = OpenApiRouter::new()
        .routes(routes!(handlers::additional_file::upload_additional_file))
        .body_limit(handlers::additional_file::additional_file_upload_body_limit());

    read_delete.merge(upload)
}

fn broadcast_key_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            handlers::contest::list_broadcast_keys,
            handlers::contest::create_broadcast_key,
        ))
        .routes(routes!(handlers::contest::revoke_broadcast_key))
}

fn broadcast_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::contest::report_broadcast_heartbeat))
        .routes(routes!(handlers::contest::read_broadcast_health))
        .routes(routes!(handlers::contest::list_broadcast_sources))
        .routes(routes!(handlers::contest::forget_broadcast_source))
        .merge(
            OpenApiRouter::new()
                .routes(routes!(handlers::contest::report_broadcast_issue))
                .body_limit(crate::services::broadcast_issue::BODY_LIMIT_BYTES),
        )
}

fn broadcast_asset_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::contest::list_broadcast_assets))
        .routes(routes!(
            handlers::contest::get_broadcast_asset,
            handlers::contest::delete_broadcast_asset,
        ))
        .merge(
            OpenApiRouter::new()
                .routes(routes!(handlers::contest::upload_broadcast_asset))
                .body_limit(handlers::contest::broadcast_asset_upload_body_limit()),
        )
}

fn contest_attachment_routes() -> OpenApiRouter<AppState> {
    let read_delete = OpenApiRouter::new()
        .routes(routes!(handlers::contest::list_contest_attachments))
        .routes(routes!(
            handlers::contest::download_contest_attachment,
            handlers::contest::delete_contest_attachment,
        ));

    let upload = OpenApiRouter::new()
        .routes(routes!(handlers::contest::upload_contest_attachment))
        .body_limit(handlers::contest::contest_attachment_upload_body_limit());

    read_delete.merge(upload)
}

fn contest_routes(submission_max_size: usize) -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            handlers::contest::list_contests,
            handlers::contest::create_contest,
        ))
        .routes(routes!(handlers::contest::bulk_delete_contests))
        .routes(routes!(
            handlers::contest::get_contest,
            handlers::contest::update_contest,
            handlers::contest::delete_contest,
        ))
        .routes(routes!(handlers::contest::copy_contest))
        .routes(routes!(handlers::contest::get_contest_my_info))
        .routes(routes!(handlers::contest::spectate_contest))
        .routes(routes!(handlers::contest::list_contest_feeds))
        .routes(routes!(handlers::contest::get_team_image))
        .routes(routes!(handlers::contest::pause_contest))
        .routes(routes!(handlers::contest::resume_contest))
        .routes(routes!(handlers::contest::list_contest_pauses))
        .routes(routes!(handlers::live::stream_contest_events))
        .routes(routes!(handlers::readiness::get_contest_readiness))
        .routes(routes!(handlers::contest::get_contest_report))
        .routes(routes!(handlers::contest::get_contest_attendance))
        .routes(routes!(
            handlers::warm::prewarm_contest,
            handlers::warm::prewarm_status,
        ))
        .nest(
            "/{id}/problems",
            contest_problem_routes(submission_max_size),
        )
        .nest("/{id}/attachments", contest_attachment_routes())
        .nest("/{id}/broadcast-assets", broadcast_asset_routes())
        .nest("/{id}/broadcast-keys", broadcast_key_routes())
        .nest("/{id}/broadcast", broadcast_routes())
        .nest("/{id}/participants", contest_participant_routes())
        .nest("/{id}/activity", contest_activity_routes())
        .nest("/{id}/submissions", contest_submission_routes())
        .nest("/{id}/config", contest_config_routes())
        .nest("/{id}/enablement", contest_enablement_routes())
        .nest("/{id}/clarifications", clarification_routes())
        .routes(routes!(
            handlers::contest::register_for_contest,
            handlers::contest::unregister_from_contest,
        ))
}

fn clarification_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            handlers::clarification::list_clarifications,
            handlers::clarification::create_clarification,
        ))
        .routes(routes!(handlers::clarification::reply_clarification))
        .routes(routes!(handlers::clarification::set_reply_public))
        .routes(routes!(handlers::clarification::resolve_clarification))
        .routes(routes!(handlers::clarification::claim_clarification))
        .routes(routes!(handlers::clarification::pin_clarification))
        .routes(routes!(handlers::clarification::answer_clarifications))
        .routes(routes!(handlers::clarification::list_clarification_judges))
        .routes(routes!(handlers::clarification::set_problem_judges))
        .routes(routes!(
            handlers::clarification::list_clarification_templates,
            handlers::clarification::create_clarification_template,
        ))
        .routes(routes!(
            handlers::clarification::delete_clarification_template
        ))
}

fn contest_activity_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::contest::get_contest_activity_summary))
        .routes(routes!(handlers::contest::list_contest_activity_flagged))
        .routes(routes!(handlers::contest::list_contest_activity_addresses))
        .routes(routes!(
            handlers::contest::list_contest_activity_address_people
        ))
        .routes(routes!(
            handlers::contest::search_contest_activity_participants
        ))
        .routes(routes!(handlers::contest::get_contest_activity_timeline))
        .routes(routes!(handlers::contest::get_contest_activity_overlap))
        .routes(routes!(handlers::contest::get_contestant_activity))
}

fn contest_submission_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::submission::list_contest_submissions))
        .routes(routes!(handlers::submission::list_my_contest_progress))
}

fn contest_problem_routes(submission_max_size: usize) -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            handlers::contest::list_contest_problems,
            handlers::contest::add_contest_problem,
        ))
        .routes(routes!(handlers::contest::reorder_contest_problems))
        .routes(routes!(
            handlers::contest::bulk_delete_contest_problems,
            handlers::contest::bulk_add_contest_problems,
        ))
        .routes(routes!(
            handlers::problem::get_contest_problem,
            handlers::contest::update_contest_problem,
            handlers::contest::remove_contest_problem,
        ))
        .routes(routes!(handlers::contest::get_contest_problem_samples))
        .routes(routes!(handlers::problem::get_contest_problem_sample))
        .routes(routes!(
            handlers::attachment::list_contest_problem_attachments
        ))
        .routes(routes!(
            handlers::attachment::download_contest_problem_attachment
        ))
        .nest("/{problem_id}/config", contest_problem_config_routes())
        .nest(
            "/{problem_id}/enablement",
            contest_problem_enablement_routes(),
        )
        .nest(
            "/{problem_id}/submissions",
            contest_problem_submission_routes(submission_max_size),
        )
        .nest(
            "/{problem_id}/code-runs",
            contest_problem_code_run_routes(submission_max_size),
        )
}

fn contest_problem_submission_routes(submission_max_size: usize) -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::submission::create_contest_submission))
        .body_limit(handlers::submission::submission_body_limit(
            submission_max_size,
        ))
}

fn contest_participant_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            handlers::contest::list_participants,
            handlers::contest::add_participant,
        ))
        .routes(routes!(handlers::contest::bulk_add_participants))
        .routes(routes!(handlers::contest::assign_seats))
        .routes(routes!(handlers::contest::remove_participant))
        .routes(routes!(handlers::contest::list_roster))
        .routes(routes!(handlers::contest::get_contest_seating))
        .routes(routes!(handlers::contest::adjust_participant_time))
        .routes(routes!(handlers::contest::list_time_adjustments))
        .routes(routes!(handlers::contest::disqualify_participants))
        .routes(routes!(handlers::contest::get_participant_disqualification))
        .routes(routes!(handlers::contest::list_disqualifications))
        .routes(routes!(handlers::contest::set_participant_seat))
        .routes(routes!(handlers::contest::set_participant_members))
        .routes(routes!(handlers::contest::set_participant_profile))
        .routes(routes!(handlers::contest::run_participant_batch))
        .routes(routes!(handlers::contest::list_participant_batches))
        .routes(routes!(handlers::contest::undo_participant_batch))
        .routes(routes!(handlers::contest::clear_team_image))
        .merge(
            OpenApiRouter::new()
                .routes(routes!(handlers::contest::set_team_images))
                .body_limit(handlers::contest::team_image_upload_body_limit()),
        )
}

fn submission_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::submission::list_submissions))
        .routes(routes!(handlers::submission::bulk_rejudge_submissions))
        .routes(routes!(handlers::submission::get_submission))
        .routes(routes!(handlers::submission::list_submission_judgements))
        .routes(routes!(handlers::submission::get_submission_judgement))
        .routes(routes!(handlers::submission::apply_submission_judgement))
        .routes(routes!(handlers::submission::discard_submission_judgement))
        .routes(routes!(handlers::submission::rejudge_submission))
}

fn problem_config_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::plugin_config::list_problem_config))
        .routes(routes!(handlers::plugin_config::list_problem_config_issues))
        .routes(routes!(
            handlers::plugin_config::list_problem_config_cascade
        ))
        .routes(routes!(
            handlers::plugin_config::get_problem_config,
            handlers::plugin_config::upsert_problem_config,
            handlers::plugin_config::delete_problem_config,
        ))
        .body_limit(handlers::plugin_config::config_body_limit())
}

fn contest_config_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::plugin_config::list_contest_config))
        .routes(routes!(handlers::plugin_config::list_contest_config_issues))
        .routes(routes!(
            handlers::plugin_config::list_contest_config_cascade
        ))
        .routes(routes!(
            handlers::plugin_config::get_contest_config,
            handlers::plugin_config::upsert_contest_config,
            handlers::plugin_config::delete_contest_config,
        ))
        .body_limit(handlers::plugin_config::config_body_limit())
}

fn contest_problem_config_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(
            handlers::plugin_config::list_contest_problem_config
        ))
        .routes(routes!(
            handlers::plugin_config::list_contest_problem_config_cascade
        ))
        .routes(routes!(
            handlers::plugin_config::get_contest_problem_config,
            handlers::plugin_config::upsert_contest_problem_config,
            handlers::plugin_config::delete_contest_problem_config,
        ))
        .body_limit(handlers::plugin_config::config_body_limit())
}

fn code_run_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(handlers::code_run::get_code_run))
}

fn problem_code_run_routes(submission_max_size: usize) -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::code_run::run_code))
        .body_limit(handlers::code_run::code_run_body_limit(submission_max_size))
}

fn contest_problem_code_run_routes(submission_max_size: usize) -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::code_run::run_contest_code))
        .body_limit(handlers::code_run::code_run_body_limit(submission_max_size))
}

fn dlq_routes() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(handlers::dlq::list_dlq_messages))
        .routes(routes!(handlers::dlq::get_dlq_stats))
        .routes(routes!(handlers::dlq::bulk_retry_dlq))
        .routes(routes!(handlers::dlq::bulk_delete_dlq))
        .routes(routes!(
            handlers::dlq::get_dlq_message,
            handlers::dlq::delete_dlq_message,
        ))
        .routes(routes!(handlers::dlq::retry_dlq_message))
}
