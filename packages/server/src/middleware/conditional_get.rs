//! Answers an unchanged read `304 Not Modified` without its body.
//!
//! Pages poll their reads (the contest, its problems, a submission being
//! judged, a plugin's board), and most polls find nothing new. A successful
//! JSON answer to a `GET` (or `HEAD`) carries an `ETag`, a SHA-256 of the
//! exact bytes served, and `Cache-Control: private, no-cache`, so the
//! browser's cache keeps the answer and revalidates it on the next poll with
//! `If-None-Match`. A matching tag gets a bodiless 304, and the browser hands
//! the page the answer it kept: the body does not cross the network again.
//! The tag is weak (`W/`) because the compression layer outside this one
//! serves the same answer gzipped or plain under it.
//!
//! The tag is a hash of the bytes, never of who asked, so a tag matches only
//! the very body this viewer would be sent now: a viewer whose answer differs
//! (another account in the same browser, a role that changed) gets a full
//! answer. An answer a handler tags itself (a shared read that knows its
//! version without rendering) keeps its tag, and the 304 decision stays the
//! handler's. An answer marked `no-store` (sign-in, tokens), a stream, a file
//! and an answer larger than [`MAX_TAGGED_BODY`] pass through untouched.

use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

/// The largest body this layer buffers to tag. Polled reads are well under
/// it; anything larger (an export) is served as it is.
pub const MAX_TAGGED_BODY: usize = 4 * 1_048_576;

/// What a tagged answer says to caches: keep it for this viewer only, and
/// ask the server before every reuse.
const REVALIDATE: HeaderValue = HeaderValue::from_static("private, no-cache");

pub async fn conditional_get(req: Request, next: Next) -> Response {
    if req.method() != Method::GET && req.method() != Method::HEAD {
        return next.run(req).await;
    }
    let if_none_match: Vec<HeaderValue> = req
        .headers()
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .cloned()
        .collect();
    let response = next.run(req).await;
    if !taggable(&response) {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let bytes = match to_bytes(body, MAX_TAGGED_BODY).await {
        Ok(bytes) => bytes,
        // Bounded by the declared length checked in `taggable`, so only a body
        // that failed while it was read lands here.
        Err(error) => {
            return crate::error::AppError::Internal(format!(
                "Failed to read a response body to tag it: {error}"
            ))
            .into_response();
        }
    };
    let tag = entity_tag(&bytes);
    parts.headers.insert(header::ETAG, tag.clone());
    if !parts.headers.contains_key(header::CACHE_CONTROL) {
        parts.headers.insert(header::CACHE_CONTROL, REVALIDATE);
    }
    if if_none_match.iter().any(|value| matches_any(value, &tag)) {
        return not_modified(parts.headers);
    }
    Response::from_parts(parts, Body::from(bytes))
}

/// Whether this layer tags `response`: a 200 JSON answer, not already tagged
/// or marked `no-store`, whose length is known and within
/// [`MAX_TAGGED_BODY`].
fn taggable(response: &Response) -> bool {
    let headers = response.headers();
    response.status() == StatusCode::OK
        && !headers.contains_key(header::ETAG)
        && headers
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("application/json"))
        && !headers
            .get_all(header::CACHE_CONTROL)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .any(|value| value.contains("no-store"))
        && axum::body::HttpBody::size_hint(response.body())
            .exact()
            .is_some_and(|len| len <= MAX_TAGGED_BODY as u64)
}

/// The weak entity tag of `bytes`.
fn entity_tag(bytes: &[u8]) -> HeaderValue {
    let digest = Sha256::digest(bytes);
    // 128 bits of the digest: a tag only has to tell one body of a URL from
    // the next.
    let hex: String = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
    HeaderValue::from_str(&format!("W/\"{hex}\"")).expect("a hex tag is a valid header value")
}

/// Whether an `If-None-Match` value names `tag` (or is `*`). A weak
/// comparison, as RFC 9110 asks of `If-None-Match`: a `W/` prefix is ignored.
fn matches_any(if_none_match: &HeaderValue, tag: &HeaderValue) -> bool {
    let Ok(value) = if_none_match.to_str() else {
        return false;
    };
    let opaque = |t: &str| t.strip_prefix("W/").unwrap_or(t).to_string();
    let tag = opaque(tag.to_str().unwrap_or_default());
    value
        .split(',')
        .map(str::trim)
        .any(|candidate| candidate == "*" || opaque(candidate) == tag)
}

/// A 304 that keeps the headers a cache updates its stored answer from.
fn not_modified(headers: HeaderMap) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NOT_MODIFIED;
    for name in [header::ETAG, header::CACHE_CONTROL, header::VARY] {
        for value in headers.get_all(&name) {
            response.headers_mut().append(name.clone(), value.clone());
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value(s: &'static str) -> HeaderValue {
        HeaderValue::from_static(s)
    }

    #[test]
    fn a_tag_is_the_same_for_the_same_bytes_and_differs_otherwise() {
        assert_eq!(entity_tag(b"{\"a\":1}"), entity_tag(b"{\"a\":1}"));
        assert_ne!(entity_tag(b"{\"a\":1}"), entity_tag(b"{\"a\":2}"));
    }

    #[test]
    fn if_none_match_names_a_tag_in_a_list_weakly_or_by_star() {
        let tag = value("\"abc\"");
        assert!(matches_any(&value("\"abc\""), &tag));
        assert!(matches_any(&value("\"x\", W/\"abc\""), &tag));
        assert!(matches_any(&value("*"), &tag));
        assert!(matches_any(&value("\"abc\""), &value("W/\"abc\"")));
        assert!(!matches_any(&value("\"abd\""), &tag));
        assert!(!matches_any(&value("abc"), &tag));
    }
}
