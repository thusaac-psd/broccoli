//! The tool downloads a server hands out at `/downloads`: the binaries the
//! release builds for machines on the contest's network, which reach this
//! server but not the internet.
//!
//! `server.downloads_dir` holds one directory per tool, named after it
//! (`stress-test`, say). Each holds `manifest.json`, listing the tool's
//! platforms, and one binary per platform, named after the platform (with
//! `.exe` on Windows). A tool that comes under its own licence may also hold
//! that licence's text as `LICENSE.txt`, served beside it and named in its
//! manifest. They are read at startup, so the server binary builds
//! without them and an image adds them as files.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use crate::extractors::path::AppPath;
use anyhow::{Context, bail};
use axum::{
    Router,
    body::{Body, Bytes},
    extract::State,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use sha2::{Digest, Sha256};

const MANIFEST: &str = "manifest.json";
/// A tool's own licence text, served beside its binaries.
const LICENSE: &str = "LICENSE.txt";

struct Binary {
    platform: String,
    /// The name a browser saves it under: `broccoli-<tool>-<platform>[.exe]`.
    filename: String,
    bytes: Bytes,
    sha256: String,
}

struct Tool {
    name: String,
    version: String,
    binaries: Vec<Binary>,
    /// The tool's licence text, when it ships with one.
    license: Option<Binary>,
    /// The manifest as served: each platform's address on this server and
    /// the digest and size of the binary this server holds.
    manifest: Bytes,
}

/// The downloads, held in memory for the life of the process.
pub struct Downloads {
    tools: Vec<Tool>,
}

/// A tool's or platform's name: lowercase letters, digits, dashes and
/// underscores, so it is safe in a path and a filename.
fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

impl Downloads {
    /// Reads the downloads from `dir`: every directory in it that holds a
    /// `manifest.json` is a tool, which must hold every binary its manifest
    /// lists. A directory with no tool holds no downloads (`Ok(None)`).
    pub fn load(dir: &Path) -> anyhow::Result<Option<Self>> {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e).with_context(|| format!("reading {}", dir.display())),
        };
        let mut tools = Vec::new();
        for entry in entries {
            let entry = entry.with_context(|| format!("reading {}", dir.display()))?;
            let path = entry.path();
            if !path.join(MANIFEST).is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if !valid_name(&name) {
                bail!(
                    "{}: a tool's directory is named with lowercase letters, digits, dashes and underscores",
                    path.display()
                );
            }
            tools.push(Tool::load(&path, name)?);
        }
        if dir.join(MANIFEST).is_file() {
            tracing::warn!(
                dir = %dir.display(),
                "the downloads directory holds a manifest.json of its own, so it is one tool's \
                 directory: server.downloads_dir names the directory holding one directory per \
                 tool (such as /srv/downloads, holding stress-test and feeds), and its own \
                 manifest is not served"
            );
        }
        if tools.is_empty() {
            return Ok(None);
        }
        tools.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(Some(Self { tools }))
    }

    fn tool(&self, name: &str) -> Option<&Tool> {
        self.tools.iter().find(|tool| tool.name == name)
    }
}

impl Tool {
    fn load(dir: &Path, name: String) -> anyhow::Result<Self> {
        let manifest_path = dir.join(MANIFEST);
        let raw = std::fs::read(&manifest_path)
            .with_context(|| format!("reading {}", manifest_path.display()))?;
        let mut manifest: serde_json::Value = serde_json::from_slice(&raw)
            .with_context(|| format!("parsing {}", manifest_path.display()))?;
        let version = manifest
            .get("version")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let platforms = manifest
            .get_mut("platforms")
            .and_then(|p| p.as_object_mut())
            .with_context(|| format!("{}: no platforms", manifest_path.display()))?;
        let mut binaries = Vec::new();
        for (platform, info) in platforms.iter_mut() {
            if !valid_name(platform) {
                bail!("{}: bad platform {platform:?}", manifest_path.display());
            }
            let ext = if platform.starts_with("windows") {
                ".exe"
            } else {
                ""
            };
            let path = dir.join(format!("{platform}{ext}"));
            let bytes =
                std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
            let sha256 = hex::encode(Sha256::digest(&bytes));
            // The served manifest names this server's copy, so a lab machine
            // that never reaches GitHub checks what it downloads here.
            if let Some(info) = info.as_object_mut() {
                info.insert("url".into(), format!("/downloads/{name}/{platform}").into());
                info.insert("sha256".into(), sha256.clone().into());
                info.insert("size_bytes".into(), bytes.len().into());
            }
            binaries.push(Binary {
                filename: format!("broccoli-{name}-{platform}{ext}"),
                platform: platform.clone(),
                bytes: Bytes::from(bytes),
                sha256,
            });
        }
        let license_path = dir.join(LICENSE);
        let license = if license_path.is_file() {
            let bytes = std::fs::read(&license_path)
                .with_context(|| format!("reading {}", license_path.display()))?;
            let sha256 = hex::encode(Sha256::digest(&bytes));
            if let Some(manifest) = manifest.as_object_mut() {
                manifest.insert(
                    "license".into(),
                    serde_json::json!({
                        "url": format!("/downloads/{name}/{LICENSE}"),
                        "sha256": sha256,
                        "size_bytes": bytes.len(),
                    }),
                );
            }
            Some(Binary {
                filename: format!("broccoli-{name}-{LICENSE}"),
                platform: LICENSE.to_string(),
                bytes: Bytes::from(bytes),
                sha256,
            })
        } else {
            None
        };
        let manifest = serde_json::to_vec_pretty(&manifest)?;
        Ok(Self {
            name,
            version,
            binaries,
            license,
            manifest: Bytes::from(manifest),
        })
    }

    fn binary(&self, platform: &str) -> Option<&Binary> {
        self.binaries.iter().find(|b| b.platform == platform)
    }
}

pub fn router(downloads: Downloads) -> Router {
    // axum/matchit forbids mixing a parameter with a literal in the same path
    // segment (`{platform}.sha256` is rejected). Instead we accept a single
    // `{file}` segment and dispatch on it in code.
    Router::new()
        .route("/downloads/{tool}/{file}", get(serve))
        .route("/downloads", get(serve_discovery))
        .route("/downloads/help", get(serve_help))
        .with_state(Arc::new(downloads))
}

fn detect_platform(user_agent: &str) -> Option<&'static str> {
    let ua = user_agent.to_ascii_lowercase();
    if ua.contains("windows") {
        Some("windows-x86_64")
    } else if ua.contains("mac os") || ua.contains("macintosh") {
        Some("macos-universal")
    } else if ua.contains("linux") {
        if ua.contains("aarch64") || ua.contains("arm64") {
            Some("linux-aarch64")
        } else {
            Some("linux-x86_64")
        }
    } else {
        None
    }
}

async fn serve_discovery(
    State(downloads): State<Arc<Downloads>>,
    headers: axum::http::HeaderMap,
) -> Response {
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let html = render_discovery_html(&downloads, env!("CARGO_PKG_VERSION"), detect_platform(ua));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .body(Body::from(html))
        .unwrap()
}

fn render_discovery_html(
    downloads: &Downloads,
    version: &str,
    recommended: Option<&str>,
) -> String {
    let mut sections = String::new();
    for tool in &downloads.tools {
        let mut rows = String::new();
        let by_platform: BTreeMap<_, _> = tool
            .binaries
            .iter()
            .map(|b| (b.platform.as_str(), b))
            .collect();
        for (platform, binary) in by_platform {
            let badge = if Some(platform) == recommended {
                r#" <span style="background:#ffd700;padding:2px 6px;border-radius:3px;font-size:0.85em;">Recommended for your platform</span>"#
            } else {
                ""
            };
            let name = &tool.name;
            let sha256 = &binary.sha256;
            rows.push_str(&format!(
                r#"<tr>
              <td><code>{platform}</code>{badge}</td>
              <td><a href="/downloads/{name}/{platform}">download</a></td>
              <td><code class="sum">{sha256}</code></td>
            </tr>"#
            ));
        }
        sections.push_str(&format!(
            r#"<h2>broccoli-{name}</h2>
  <p>Version <code>{tool_version}</code> ·
     <a href="/downloads/{name}/manifest.json">manifest.json</a>{license}</p>
  <table>
    <thead><tr><th>Platform</th><th>Binary</th><th>SHA-256</th></tr></thead>
    <tbody>{rows}</tbody>
  </table>
"#,
            name = tool.name,
            tool_version = tool.version,
            license = if tool.license.is_some() {
                format!(
                    r#" · <a href="/downloads/{}/{LICENSE}">licence</a>"#,
                    tool.name
                )
            } else {
                String::new()
            },
        ));
    }
    format!(
        r#"<!doctype html>
<html><head>
  <meta charset="utf-8">
  <title>Broccoli downloads</title>
  <style>
    body {{ font-family: system-ui, sans-serif; max-width: 860px; margin: 2em auto; padding: 0 1em; }}
    table {{ border-collapse: collapse; width: 100%; margin: 1em 0; }}
    td, th {{ padding: 0.5em; border-bottom: 1px solid #ddd; text-align: left; }}
    code {{ background: #f4f4f4; padding: 2px 4px; border-radius: 3px; }}
    code.sum {{ font-size: 0.8em; word-break: break-all; }}
  </style>
</head><body>
  <h1>Broccoli downloads</h1>
  <p>Server version: <code>{version}</code></p>
  <p>Pick the binary for your platform. After download, see
     <a href="/downloads/help">trouble running?</a> for OS-specific notes.
     A checksum from this server catches a damaged download, not a
     tampered server: compare it with the release's own when that matters.</p>
  {sections}
</body></html>
"#
    )
}

async fn serve_help() -> Response {
    let html = r#"<!doctype html>
<html><head><meta charset="utf-8"><title>Trouble running a Broccoli download</title>
<style>body{font-family:system-ui,sans-serif;max-width:720px;margin:2em auto;padding:0 1em;}
code,pre{background:#f4f4f4;padding:2px 4px;border-radius:3px;}
pre{padding:1em;overflow-x:auto;}</style></head><body>
<h1>Trouble running?</h1>
<p>The binaries are not code-signed in v1. Each OS has a one-line workaround:</p>

<h2>macOS</h2>
<p>If macOS says "cannot be opened because the developer cannot be verified":</p>
<pre>xattr -d com.apple.quarantine ./broccoli-stress-test-macos-universal</pre>
<p>Or right-click the binary in Finder, choose Open, then click Open in the dialog.</p>

<h2>Windows</h2>
<p>If SmartScreen warns "Microsoft Defender prevented an unrecognized app from starting":</p>
<ol><li>Click <strong>More info</strong>.</li>
<li>Click <strong>Run anyway</strong>.</li></ol>
<p>Or in PowerShell: <code>Unblock-File .\broccoli-stress-test-windows-x86_64.exe</code></p>

<h2>Linux</h2>
<pre>chmod +x ./broccoli-stress-test-linux-x86_64
./broccoli-stress-test-linux-x86_64 --help</pre>

<p><a href="/downloads">&larr; back to downloads</a></p>
</body></html>
"#;
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .body(Body::from(html))
        .unwrap()
}

async fn serve(
    State(downloads): State<Arc<Downloads>>,
    AppPath((tool, file)): AppPath<(String, String)>,
) -> Response {
    let Some(tool) = downloads.tool(&tool) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if file == MANIFEST {
        return Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::CACHE_CONTROL, "no-cache")
            .body(Body::from(tool.manifest.clone()))
            .unwrap();
    }
    let (platform, checksum) = match file.strip_suffix(".sha256") {
        Some(platform) => (platform, true),
        None => (file.as_str(), false),
    };
    if platform == LICENSE {
        let Some(license) = &tool.license else {
            return StatusCode::NOT_FOUND.into_response();
        };
        return if checksum {
            serve_sha256(license)
        } else {
            serve_license(license)
        };
    }
    let Some(binary) = tool.binary(platform) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if checksum {
        serve_sha256(binary)
    } else {
        serve_binary(binary)
    }
}

fn serve_license(license: &Binary) -> Response {
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from(license.bytes.clone()))
        .unwrap()
}

fn serve_binary(binary: &Binary) -> Response {
    let etag = format!("\"{}\"", binary.sha256);
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{}\"", binary.filename),
        )
        .header(header::CACHE_CONTROL, "no-cache")
        .header(header::ETAG, HeaderValue::from_str(&etag).unwrap())
        .body(Body::from(binary.bytes.clone()))
        .unwrap()
}

fn serve_sha256(binary: &Binary) -> Response {
    let body = format!("{}  {}\n", binary.sha256, binary.filename);
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from(body))
        .unwrap()
}
