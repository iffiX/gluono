//! The window's page: `frontend/` embedded in the program, served at `/`
//! with the files it loads beside it. The frame carries both catalogs. These
//! routes hold no fact of the machine and take no machine key.

use std::sync::Arc;

use axum::Router;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, HeaderName};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use crate::constants::{
    PAGE_APP_JS, PAGE_BRIDGE_JS, PAGE_CHINESE_CATALOG, PAGE_CONTENT_SECURITY_POLICY,
    PAGE_ENGLISH_CATALOG, PAGE_INDEX_HTML, PAGE_STYLE_CSS, PAGE_WORDS_SLOT,
};
use crate::control::server::ServiceContext;

/// Returns the routes of the page's files.
pub(super) fn routes() -> Router<Arc<ServiceContext>> {
    let mut router = Router::new();
    for (path, _, _) in page_files() {
        router = router.route(path, get(move || async move { page_file(path) }));
    }
    router
}

/// Returns whether a path is a file of the page.
pub(super) fn is_page_path(path: &str) -> bool {
    page_files()
        .iter()
        .any(|(file_path, _, _)| *file_path == path)
}

/// Returns the frame with both catalogs written into its slot, `<`
/// escaped so no text closes the element.
pub(super) fn page_frame() -> String {
    let catalogs = format!(
        "{{\"en\":{},\"zh-CN\":{}}}",
        PAGE_ENGLISH_CATALOG.trim(),
        PAGE_CHINESE_CATALOG.trim()
    )
    .replace('<', "\\u003c");
    let filled = PAGE_WORDS_SLOT.replace("{}", &catalogs);
    PAGE_INDEX_HTML.replace(PAGE_WORDS_SLOT, &filled)
}

/// Returns each file of the page: its path, its media type and its text.
/// The frame's text is written at the request.
fn page_files() -> [(&'static str, &'static str, &'static str); 6] {
    [
        ("/", "text/html; charset=utf-8", ""),
        ("/app.js", "text/javascript; charset=utf-8", PAGE_APP_JS),
        (
            "/bridge.js",
            "text/javascript; charset=utf-8",
            PAGE_BRIDGE_JS,
        ),
        ("/style.css", "text/css; charset=utf-8", PAGE_STYLE_CSS),
        ("/locales/en.json", "application/json", PAGE_ENGLISH_CATALOG),
        (
            "/locales/zh-CN.json",
            "application/json",
            PAGE_CHINESE_CATALOG,
        ),
    ]
}

/// Returns a file of the page with its media type and its policy.
fn page_file(path: &str) -> Response {
    let Some((_, media_type, text)) = page_files()
        .into_iter()
        .find(|(file_path, _, _)| *file_path == path)
    else {
        return axum::http::StatusCode::NOT_FOUND.into_response();
    };
    let body = if path == "/" {
        page_frame()
    } else {
        text.to_owned()
    };
    (
        [
            (CONTENT_TYPE, media_type),
            (CACHE_CONTROL, "no-store"),
            (
                HeaderName::from_static("content-security-policy"),
                PAGE_CONTENT_SECURITY_POLICY,
            ),
            (HeaderName::from_static("x-content-type-options"), "nosniff"),
        ],
        body,
    )
        .into_response()
}

#[cfg(test)]
// A test fails by panicking.
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::errors::RefusalCode;

    #[test]
    fn the_frame_carries_both_catalogs_in_its_slot() {
        let frame = page_frame();
        assert!(!frame.contains(PAGE_WORDS_SLOT));
        let start = frame
            .find(r#"<script id="words" type="application/json">"#)
            .unwrap();
        let text = &frame[start..];
        let json = &text[text.find('>').unwrap() + 1..text.find("</script>").unwrap()];
        let catalogs: BTreeMap<String, BTreeMap<String, String>> =
            serde_json::from_str(json).unwrap();
        assert_eq!(catalogs["en"]["page.repositories"], "Repositories");
        assert_eq!(catalogs["zh-CN"]["page.repositories"], "仓库");
        assert!(frame.find("bridge.js").unwrap() < frame.find("app.js").unwrap());
    }

    #[test]
    fn only_the_page_s_files_are_page_paths() {
        for path in [
            "/",
            "/app.js",
            "/bridge.js",
            "/style.css",
            "/locales/en.json",
        ] {
            assert!(is_page_path(path), "{path}");
        }
        for path in [
            "/api/state",
            "/api/version",
            "/index.html",
            "/s/x/a/b/objects/batch",
        ] {
            assert!(!is_page_path(path), "{path}");
        }
    }

    #[test]
    fn every_refusal_code_has_an_entry_in_both_page_catalogs() {
        for catalog in [PAGE_ENGLISH_CATALOG, PAGE_CHINESE_CATALOG] {
            let words: BTreeMap<String, String> = serde_json::from_str(catalog).unwrap();
            for code in RefusalCode::ALL {
                let key = format!("code.{}", code.as_str());
                assert!(words.contains_key(&key), "{key} missing");
            }
        }
    }
}
