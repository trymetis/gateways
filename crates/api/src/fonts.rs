use std::fmt::Write;
use std::sync::LazyLock;

use axum::extract::Path;
use axum::http::HeaderValue;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

use crate::error::ApiError;

const INTER: &[u8] = include_bytes!("../fonts/inter-latin-wght-normal.woff2");
const MONO: &[u8] = include_bytes!("../fonts/jetbrains-mono-latin-wght-normal.woff2");

#[derive(Debug)]
pub struct Font {
    pub file: String,
    pub url: String,
    bytes: &'static [u8],
}

impl Font {
    #[must_use]
    pub const fn bytes(&self) -> &'static [u8] {
        self.bytes
    }

    fn new(family: &str, bytes: &'static [u8]) -> Self {
        let stamp = Sha256::digest(bytes)
            .iter()
            .take(6)
            .fold(String::new(), |mut stamp, byte| {
                let _ = write!(stamp, "{byte:02x}");
                stamp
            });
        let file = format!("{family}-{stamp}.woff2");
        Self {
            url: format!("/fonts/{file}"),
            file,
            bytes,
        }
    }
}

#[derive(Debug)]
pub struct Fonts {
    pub inter: Font,
    pub mono: Font,
}

pub static FONTS: LazyLock<Fonts> = LazyLock::new(|| Fonts {
    inter: Font::new("inter", INTER),
    mono: Font::new("jetbrains-mono", MONO),
});

#[utoipa::path(
    get,
    path = "/fonts/{file}",
    params(("file" = String, Path, description = "A font file the pages name")),
    responses(
        (status = 200, description = "The font, cached for a year", content_type = "font/woff2"),
        (status = 404, description = "No font has that name", body = crate::error::ErrorBody),
    ),
    tag = "pages"
)]
pub async fn font(Path(file): Path<String>) -> Response {
    let Some(font) = [&FONTS.inter, &FONTS.mono]
        .into_iter()
        .find(|font| font.file == file)
    else {
        return ApiError::not_found("No font has that name.").into_response();
    };
    (
        [
            (CONTENT_TYPE, HeaderValue::from_static("font/woff2")),
            (
                CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=31536000, immutable"),
            ),
        ],
        font.bytes,
    )
        .into_response()
}

#[cfg(test)]
mod tests;
