use std::path::PathBuf;

use server::routes::downloads::Downloads;

use crate::common::{SpawnOptions, TestApp};

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/downloads")
}

async fn spawn_with_downloads() -> TestApp {
    TestApp::spawn_with_options(SpawnOptions {
        downloads_dir: Some(fixture_dir()),
        ..Default::default()
    })
    .await
}

#[tokio::test]
async fn no_downloads_dir_serves_no_downloads() {
    let app = TestApp::spawn().await;
    let resp = app
        .get_without_token("/downloads/stress-test/linux-x86_64")
        .await;
    assert_eq!(resp.status, 404);
}

#[test]
fn a_dir_without_a_tool_holds_no_downloads() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("empty")).unwrap();
    assert!(Downloads::load(dir.path()).unwrap().is_none());
    assert!(
        Downloads::load(&dir.path().join("missing"))
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_tool_directory_given_as_the_downloads_directory_holds_nothing_and_warns() {
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Log {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    let loaded = tracing::subscriber::with_default(subscriber, || {
        Downloads::load(&fixture_dir().join("stress-test")).unwrap()
    });
    assert!(loaded.is_none());
    let log = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("WARN"), "{log}");
    assert!(log.contains("one directory per tool"), "{log}");

    // The parent of the tool directories loads without a warning.
    let quiet = Log::default();
    let writer = quiet.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .finish();
    let loaded =
        tracing::subscriber::with_default(subscriber, || Downloads::load(&fixture_dir()).unwrap());
    assert!(loaded.is_some());
    assert!(quiet.0.lock().unwrap().is_empty());
}

#[test]
fn a_manifest_without_every_binary_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("stress-test")).unwrap();
    std::fs::copy(
        fixture_dir().join("stress-test/manifest.json"),
        dir.path().join("stress-test/manifest.json"),
    )
    .unwrap();
    let err = Downloads::load(dir.path()).err().unwrap();
    assert!(format!("{err:#}").contains("stress-test/linux-"), "{err:#}");
}

#[tokio::test]
async fn downloads_serves_linux_x86_64_binary() {
    let app = spawn_with_downloads().await;
    let resp = app
        .get_without_token("/downloads/stress-test/linux-x86_64")
        .await;
    assert_eq!(resp.status, 200);
    assert_eq!(
        resp.headers.get("content-type").unwrap(),
        "application/octet-stream"
    );
    let cd = resp
        .headers
        .get("content-disposition")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(cd.contains("attachment"));
    assert!(cd.contains("broccoli-stress-test-linux-x86_64"));
    assert_eq!(resp.text.as_bytes(), b"FIXTURE-LINUX-X86");
}

#[tokio::test]
async fn downloads_serves_windows_binary_with_exe_filename() {
    let app = spawn_with_downloads().await;
    let resp = app
        .get_without_token("/downloads/stress-test/windows-x86_64")
        .await;
    assert_eq!(resp.status, 200);
    let cd = resp
        .headers
        .get("content-disposition")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(cd.contains("broccoli-stress-test-windows-x86_64.exe"));
}

#[tokio::test]
async fn downloads_unknown_platform_returns_404() {
    let app = spawn_with_downloads().await;
    let resp = app
        .get_without_token("/downloads/stress-test/freebsd-x86_64")
        .await;
    assert_eq!(resp.status, 404);
}

#[tokio::test]
async fn downloads_serves_sha256_file() {
    let app = spawn_with_downloads().await;
    let resp = app
        .get_without_token("/downloads/stress-test/linux-x86_64.sha256")
        .await;
    assert_eq!(resp.status, 200);
    assert_eq!(
        resp.headers.get("content-type").unwrap(),
        "text/plain; charset=utf-8"
    );
    assert!(resp.text.contains("broccoli-stress-test-linux-x86_64"));
    assert_eq!(resp.text.split_whitespace().next().unwrap().len(), 64);
}

#[tokio::test]
async fn manifest_endpoint_returns_json_with_all_platforms() {
    let app = spawn_with_downloads().await;
    let resp = app
        .get_without_token("/downloads/stress-test/manifest.json")
        .await;
    assert_eq!(resp.status, 200);
    let platforms = resp
        .body
        .get("platforms")
        .and_then(|p| p.as_object())
        .unwrap();
    for key in [
        "linux-x86_64",
        "linux-aarch64",
        "windows-x86_64",
        "macos-universal",
    ] {
        assert!(
            platforms.get(key).is_some(),
            "manifest missing platform {key}"
        );
    }
    assert!(resp.body.get("version").is_some());
}

#[tokio::test]
async fn manifest_rewrites_urls_to_relative_server_paths() {
    let app = spawn_with_downloads().await;
    let resp = app
        .get_without_token("/downloads/stress-test/manifest.json")
        .await;
    let url = resp
        .body
        .pointer("/platforms/linux-x86_64/url")
        .and_then(|v| v.as_str())
        .unwrap();
    assert_eq!(url, "/downloads/stress-test/linux-x86_64", "got {url}");
    assert!(
        !url.contains("github.com"),
        "manifest leaked github URL: {url}"
    );
}

#[tokio::test]
async fn every_tool_is_served_with_its_own_manifest_and_digests() {
    let app = spawn_with_downloads().await;
    let resp = app.get_without_token("/downloads/agent/linux-x86_64").await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.text.as_bytes(), b"FIXTURE-AGENT-X86");
    let cd = resp.headers.get("content-disposition").unwrap();
    assert!(cd.to_str().unwrap().contains("broccoli-agent-linux-x86_64"));
    let sum = app
        .get_without_token("/downloads/agent/linux-x86_64.sha256")
        .await;
    let digest = sum.text.split_whitespace().next().unwrap().to_string();
    // The manifest carries the digest and size of the copy served here.
    let resp = app
        .get_without_token("/downloads/agent/manifest.json")
        .await;
    assert_eq!(resp.status, 200);
    let linux = &resp.body["platforms"]["linux-x86_64"];
    assert_eq!(linux["sha256"], digest.as_str(), "{}", resp.text);
    assert_eq!(linux["size_bytes"], 17);
    assert_eq!(linux["url"], "/downloads/agent/linux-x86_64");
    assert!(resp.body["platforms"].get("windows-x86_64").is_none());
    // A platform the tool does not ship and an unknown tool are not found.
    let resp = app
        .get_without_token("/downloads/agent/windows-x86_64")
        .await;
    assert_eq!(resp.status, 404);
    let resp = app
        .get_without_token("/downloads/nothing/linux-x86_64")
        .await;
    assert_eq!(resp.status, 404);
}

#[tokio::test]
async fn the_stress_test_manifest_names_the_digests_served_here() {
    let app = spawn_with_downloads().await;
    let resp = app
        .get_without_token("/downloads/stress-test/manifest.json")
        .await;
    let sha = resp.body["platforms"]["linux-x86_64"]["sha256"]
        .as_str()
        .unwrap()
        .to_string();
    let sum = app
        .get_without_token("/downloads/stress-test/linux-x86_64.sha256")
        .await;
    assert!(sum.text.starts_with(&sha), "{} vs {}", sum.text, sha);
}

#[tokio::test]
async fn discovery_page_renders_with_all_platforms() {
    let app = spawn_with_downloads().await;
    let resp = app.get_without_token("/downloads").await;
    assert_eq!(resp.status, 200);
    assert_eq!(
        resp.headers.get("content-type").unwrap(),
        "text/html; charset=utf-8"
    );
    for platform in [
        "linux-x86_64",
        "linux-aarch64",
        "windows-x86_64",
        "macos-universal",
    ] {
        assert!(
            resp.text.contains(platform),
            "discovery page missing {platform}"
        );
    }
    assert!(resp.text.contains("broccoli-stress-test"));
    assert!(resp.text.contains("broccoli-agent"));
    // The page says what a checksum from the same server is worth.
    assert!(resp.text.contains("tampered"));
}

#[tokio::test]
async fn help_page_documents_macos_workaround() {
    let app = spawn_with_downloads().await;
    let resp = app.get_without_token("/downloads/help").await;
    assert_eq!(resp.status, 200);
    assert!(resp.text.contains("xattr"));
    assert!(
        resp.text.to_lowercase().contains("smartscreen")
            || resp.text.to_lowercase().contains("windows")
    );
    assert!(resp.text.contains("chmod +x"));
}

#[tokio::test]
async fn a_tool_s_licence_is_served_beside_it_and_named_in_its_manifest() {
    let app = spawn_with_downloads().await;
    let resp = app.get_without_token("/downloads/agent/LICENSE.txt").await;
    assert_eq!(resp.status, 200);
    assert_eq!(
        resp.headers.get("content-type").unwrap(),
        "text/plain; charset=utf-8"
    );
    assert_eq!(resp.text, "FIXTURE AGENT LICENCE\n");
    let sum = app
        .get_without_token("/downloads/agent/LICENSE.txt.sha256")
        .await;
    let digest = sum.text.split_whitespace().next().unwrap().to_string();
    let manifest = app
        .get_without_token("/downloads/agent/manifest.json")
        .await;
    assert_eq!(
        manifest.body["license"]["url"],
        "/downloads/agent/LICENSE.txt"
    );
    assert_eq!(manifest.body["license"]["sha256"], digest.as_str());
    // The licence is no platform, and a tool with none serves none.
    assert!(manifest.body["platforms"].get("LICENSE.txt").is_none());
    let none = app
        .get_without_token("/downloads/stress-test/LICENSE.txt")
        .await;
    assert_eq!(none.status, 404);
    let page = app.get_without_token("/downloads").await;
    assert!(page.text.contains(r#"href="/downloads/agent/LICENSE.txt""#));
    assert!(!page.text.contains("/downloads/stress-test/LICENSE.txt"));
}
