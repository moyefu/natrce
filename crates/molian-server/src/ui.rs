use axum::{
    http::{header, StatusCode, Uri},
    response::{Html, IntoResponse, Response},
};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../web/server-ui/dist"]
struct ServerAssets;

pub async fn static_handler(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };

    if let Some(file) = ServerAssets::get(path) {
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        return (
            [(header::CONTENT_TYPE, mime.as_ref().to_string())],
            file.data.into_owned(),
        )
            .into_response();
    }

    if let Some(index) = ServerAssets::get("index.html") {
        return Html(String::from_utf8_lossy(&index.data).into_owned()).into_response();
    }

    (
        StatusCode::NOT_FOUND,
        "MoLian Server UI dist not found. Run scripts/build-web.ps1 first.",
    )
        .into_response()
}
