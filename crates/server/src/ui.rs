//! The UI is plain HTML, CSS and ES modules, embedded in the binary so a single
//! executable is the whole app. Set `ASSET_STUDIO_UI_DIR` to serve it from disk instead
//! while working on the UI.

use axum::extract::Path;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

macro_rules! embedded {
    ($($path:literal),* $(,)?) => {
        &[$(($path, include_bytes!(concat!("../ui/", $path)) as &[u8])),*]
    };
}

static FILES: &[(&str, &[u8])] = embedded![
    "index.html",
    "css/app.css",
    "js/main.js",
    "js/api.js",
    "js/dom.js",
    "js/i18n.js",
    "js/store.js",
    "js/icons.js",
    "js/library.js",
    "js/panels.js",
    "js/canvas.js",
    "js/stage.js",
    "js/dialogs.js",
    "js/figure.js",
    "js/studio.js",
    "js/wardrobe.js",
    "js/viewport.js",
    "js/film.js",
    "js/film-stage.js",
    "js/prefs.js",
    "js/sound.js",
    "vendor/three/three.module.js",
    "vendor/three/three.core.js",
    "i18n/en.json",
    "i18n/id.json",
    "fonts/bricolage-grotesque.woff2",
    "fonts/inter.woff2",
];

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn serve(path: &str) -> Response {
    let Some((name, embedded)) = FILES.iter().find(|(name, _)| *name == path) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // Only names from the embedded list are ever joined to the directory.
    let from_disk = std::env::var("ASSET_STUDIO_UI_DIR")
        .ok()
        .and_then(|dir| std::fs::read(std::path::Path::new(&dir).join(name)).ok());
    let body = from_disk.unwrap_or_else(|| embedded.to_vec());
    let mut response = body.into_response();
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(content_type(name)),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}

pub async fn index() -> Response {
    serve("index.html")
}

pub async fn file(Path(path): Path<String>) -> Response {
    serve(&path)
}
