use serde_json::json;

use crate::common::E2eTestApp;

/// A deployment whose plugin-wide print config holds a station token, whose
/// problem stores its own compile flags, and a contest using the problem.
/// Returns the admin token, the problem and the contest.
async fn configured_everywhere(app: &E2eTestApp, admin_name: &str) -> (String, i32, i32) {
    let admin = app
        .create_user_with_role(admin_name, "password", "admin")
        .await;
    let problem_id = app.create_problem(&admin, "Access").await;
    let contest_id = app.create_contest(&admin, "Access Cup", true, true).await;
    app.add_problem_to_contest(contest_id, problem_id, &admin)
        .await;
    let res = app
        .put_with_token(
            "/api/v1/admin/plugins/print/config/print",
            &json!({ "config": {
                "banner": "Global banner",
                "stations": [{ "name": "desk", "token": "station-secret-token" }],
            }}),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    let res = app
        .put_with_token(
            &format!("/api/v1/problems/{problem_id}/config/standard-languages/compilation"),
            &json!({ "config": { "cpp": { "flags": ["-O3", "-problem-only"] } } }),
            &admin,
        )
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    (admin, problem_id, contest_id)
}

/// A field a schema marks secret (`secret = true`, `writeOnly` in the JSON
/// schema) never leaves the server: every read answers it as null and lists
/// it as set. A write that sends null keeps the stored secret, so saving the
/// form unchanged leaves a print station able to sign in.
#[tokio::test(flavor = "multi_thread")]
async fn a_secret_config_field_is_never_read_back_and_survives_an_unchanged_save() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let (admin, problem_id, contest_id) = configured_everywhere(&app, "secret_admin").await;
    let station_works = || async {
        app.client
            .get(format!(
                "{}/api/v1/p/print/api/plugins/print/stations/jobs",
                app.base_url
            ))
            .header("Authorization", "PrintStation station-secret-token")
            .send()
            .await
            .expect("station request")
            .status()
            .as_u16()
    };
    assert_eq!(station_works().await, 200);

    let config = "/api/v1/admin/plugins/print/config/print";
    for path in [
        config.to_string(),
        "/api/v1/admin/plugins/print/config".to_string(),
        format!("/api/v1/contests/{contest_id}/config/cascade"),
        format!("/api/v1/contests/{contest_id}/problems/{problem_id}/config/cascade"),
        format!("/api/v1/contests/{contest_id}/config"),
    ] {
        let res = app.get_with_token(&path, &admin).await;
        assert_eq!(res.status, 200, "{path}: {}", res.text);
        assert!(
            !res.text.contains("station-secret-token"),
            "{path}: {}",
            res.text
        );
    }
    let res = app.get_with_token(config, &admin).await;
    assert!(
        res.body["config"]["stations"][0]["token"]["$secret"].is_string(),
        "a set secret reads as its ref: {}",
        res.text
    );
    assert_eq!(
        res.body["config"]["stations"][0]["name"], "desk",
        "{}",
        res.text
    );

    // The form saves what it read: the secret comes back as its ref.
    let mut unchanged = res.body["config"].clone();
    unchanged["banner"] = json!("Renamed banner");
    let res = app
        .put_with_token(config, &json!({ "config": unchanged }), &admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(!res.text.contains("station-secret-token"), "{}", res.text);
    assert_eq!(station_works().await, 200, "the stored token is kept");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_config_write_that_leaves_the_toggle_out_keeps_it() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("cfg_toggle_admin", "password", "admin")
        .await;
    let path = "/api/v1/admin/plugins/print/config/print";
    let put = |body: serde_json::Value| {
        let (app, admin) = (&app, &admin);
        async move {
            let res = app.put_with_token(path, &body, admin).await;
            assert_eq!(res.status, 200, "{}", res.text);
            res.body
        }
    };

    put(json!({ "config": { "banner": "one" }, "enabled": false, "position": 3 })).await;
    let kept = put(json!({ "config": { "banner": "two" } })).await;
    assert_eq!(kept["enabled"], json!(false), "{kept}");
    assert_eq!(kept["position"], json!(3), "{kept}");
    assert_eq!(kept["config"]["banner"], json!("two"), "{kept}");

    let cleared = put(json!({ "config": { "banner": "two" }, "enabled": null })).await;
    assert_eq!(cleared["enabled"], json!(null), "{cleared}");
    assert_eq!(cleared["position"], json!(3), "{cleared}");
}

/// A bundle never carries a secret config field. Restored over the server
/// it came from, the stored secret stays; restored onto another server, the
/// field is unset, and a print station that signs in with it is refused
/// until someone sets its token again.
#[tokio::test(flavor = "multi_thread")]
async fn a_bundle_withholds_a_secret_config_field() {
    use server::bundle::{ImportOptions, Selection};
    use std::io::Read;

    const TOKEN: &str = "contest-station-token";
    // A contest's station names its contest on every request.
    async fn station(app: &E2eTestApp, contest_id: i32) -> u16 {
        app.client
            .get(format!(
                "{}/api/v1/p/print/api/plugins/print/stations/jobs?contest_id={contest_id}",
                app.base_url
            ))
            .header("Authorization", format!("PrintStation {TOKEN}"))
            .send()
            .await
            .expect("station request")
            .status()
            .as_u16()
    }
    let stations = json!({ "config": { "stations": [{ "name": "desk", "token": TOKEN }] } });

    let source = E2eTestApp::start(crate::common::stack()).await;
    let admin = source
        .create_user_with_role("bundle_secret_admin", "password", "admin")
        .await;
    let contest_id = source
        .create_contest(&admin, "Bundle Cup", true, true)
        .await;
    let config = format!("/api/v1/contests/{contest_id}/config/print/print");
    let res = source.put_with_token(&config, &stations, &admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(station(&source, contest_id).await, 200);

    let archive = source.export_bundle(Selection::Contest(contest_id)).await;
    let mut unpacked = Vec::new();
    flate2::read::GzDecoder::new(&archive[..])
        .read_to_end(&mut unpacked)
        .expect("a gzip archive");
    assert!(
        !String::from_utf8_lossy(&unpacked).contains(TOKEN),
        "the bundle carries the station token"
    );

    source
        .import_bundle(
            &archive,
            ImportOptions {
                replace_contest: true,
                ..ImportOptions::default()
            },
        )
        .await;
    assert_eq!(
        station(&source, contest_id).await,
        200,
        "restored over its source, the stored token stays"
    );

    let target = E2eTestApp::start(crate::common::stack()).await;
    target
        .import_bundle(&archive, ImportOptions::default())
        .await;
    assert_eq!(
        station(&target, contest_id).await,
        403,
        "no token is set on the target"
    );
    let target_admin = target
        .create_user_with_role("bundle_secret_target_admin", "password", "admin")
        .await;
    let res = target.get_with_token(&config, &target_admin).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(res.body["config"]["stations"], json!([{ "name": "desk" }]));

    let res = target
        .put_with_token(&config, &stations, &target_admin)
        .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert_eq!(station(&target, contest_id).await, 200);
}

/// A secret belongs to the item it was set on: saving the stations back
/// with the refs a read showed keeps each station's own token whatever the
/// form deleted, inserted or moved, and a station whose name changed has no
/// stored token its ref keeps.
#[tokio::test(flavor = "multi_thread")]
async fn a_secret_stays_with_its_item_through_delete_insert_and_reorder() {
    let app = E2eTestApp::start(crate::common::stack()).await;
    let admin = app
        .create_user_with_role("secret_items_admin", "password", "admin")
        .await;
    let config = "/api/v1/admin/plugins/print/config/print";
    let save = |stations: serde_json::Value| {
        let (app, admin) = (&app, &admin);
        async move {
            app.put_with_token(
                config,
                &json!({ "config": { "stations": stations } }),
                admin,
            )
            .await
        }
    };
    let signs_in = |token: &'static str| {
        let app = &app;
        async move {
            app.client
                .get(format!(
                    "{}/api/v1/p/print/api/plugins/print/stations/jobs",
                    app.base_url
                ))
                .header("Authorization", format!("PrintStation {token}"))
                .send()
                .await
                .expect("station request")
                .status()
                .as_u16()
                == 200
        }
    };

    // The ref a response shows for station `name`'s token.
    let shown = |res: &test_support::TestResponse, name: &str| {
        res.body["config"]["stations"]
            .as_array()
            .and_then(|stations| stations.iter().find(|s| s["name"] == name))
            .map(|station| station["token"].clone())
            .unwrap_or_else(|| panic!("no station {name}: {}", res.text))
    };

    let res = save(json!([
        { "name": "alpha", "token": "token-a" },
        { "name": "beta", "token": "token-b" },
    ]))
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(signs_in("token-a").await && signs_in("token-b").await);
    let beta = shown(&res, "beta");

    // alpha deleted: beta keeps its own token, and alpha's no longer signs in.
    let res = save(json!([{ "name": "beta", "token": beta }])).await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(
        !signs_in("token-a").await,
        "a deleted station's token is gone"
    );
    assert!(signs_in("token-b").await, "beta keeps its token");

    // A station inserted before beta.
    let res = save(json!([
        { "name": "gamma", "token": "token-g" },
        { "name": "beta", "token": beta },
    ]))
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(signs_in("token-g").await && signs_in("token-b").await);
    let gamma = shown(&res, "gamma");

    // Reordered.
    let res = save(json!([
        { "name": "beta", "token": beta },
        { "name": "gamma", "token": gamma },
    ]))
    .await;
    assert_eq!(res.status, 200, "{}", res.text);
    assert!(signs_in("token-g").await && signs_in("token-b").await);
    let read = app.get_with_token(config, &admin).await;
    assert_eq!(
        read.body["config"]["stations"],
        json!([{ "name": "beta", "token": beta }, { "name": "gamma", "token": gamma }]),
        "{}",
        read.text
    );

    // Renamed: the stored station of the new name holds no token beta's ref
    // keeps.
    let res = save(json!([
        { "name": "renamed", "token": beta },
        { "name": "gamma", "token": gamma },
    ]))
    .await;
    assert_eq!(res.status, 400, "{}", res.text);
    assert_eq!(
        res.body["details"]["fields"][0]["path"], "stations[0].token",
        "{}",
        res.text
    );
    assert_eq!(
        res.body["details"]["fields"][0]["kind"], "secret_not_stored",
        "{}",
        res.text
    );
    assert!(signs_in("token-b").await, "a refused save changes nothing");
}
