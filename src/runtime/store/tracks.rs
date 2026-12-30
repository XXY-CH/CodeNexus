//! Core Problem Media Asset Hosting (strict magic-byte image validation, zero SVG/HTML).
//! Curated training tracks live exclusively in `codenexus-learning`.

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rand_core::{OsRng, RngCore};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{Result, Store};
use crate::identity::{Principal, Role};

pub const MAX_MEDIA_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug)]
pub enum TrackMediaError {
    Forbidden,
    Invalid(&'static str),
    NotFound,
}

impl std::fmt::Display for TrackMediaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Forbidden => f.write_str("forbidden"),
            Self::Invalid(msg) => f.write_str(msg),
            Self::NotFound => f.write_str("not_found"),
        }
    }
}

impl std::error::Error for TrackMediaError {}

#[derive(Debug, Clone, Serialize)]
pub struct MediaAssetMeta {
    pub media_id: String,
    pub url: String,
    pub content_type: String,
    pub size_bytes: usize,
    pub sha256: String,
    pub markdown: String,
}

/// Strictly detect raster image MIME type solely from file magic bytes.
/// Blocks SVG, HTML, JS, PDF, and arbitrary binary payloads.
pub fn detect_image_content_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() < 12 || bytes.len() > MAX_MEDIA_BYTES {
        return None;
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

impl Store {
    pub fn upload_media_asset(
        &mut self,
        teacher: &Principal,
        raw_bytes: &[u8],
    ) -> Result<MediaAssetMeta> {
        if teacher.role() != Role::Teacher {
            return Err(TrackMediaError::Forbidden.into());
        }
        if raw_bytes.is_empty() || raw_bytes.len() > MAX_MEDIA_BYTES {
            return Err(TrackMediaError::Invalid("image must be between 1 byte and 2 MiB").into());
        }
        let Some(content_type) = detect_image_content_type(raw_bytes) else {
            return Err(TrackMediaError::Invalid(
                "unsupported image format (only PNG, JPEG, GIF, and WEBP magic bytes are accepted)",
            )
            .into());
        };
        let mut digest = Sha256::new();
        digest.update(raw_bytes);
        let sha_hex: String = digest
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let mut rnd = [0u8; 12];
        OsRng.try_fill_bytes(&mut rnd)?;
        let ext = match content_type {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/gif" => "gif",
            _ => "webp",
        };
        let media_id = format!("{}.{ext}", URL_SAFE_NO_PAD.encode(rnd));
        let size_i32 = i32::try_from(raw_bytes.len())?;
        self.client.execute(
            "INSERT INTO public.codenexus_v2_media_assets
                 (media_id, uploader_id, content_type, bytes, size_bytes, sha256)
             VALUES ($1, $2, $3, $4, $5, $6)",
            &[
                &media_id,
                &teacher.id(),
                &content_type,
                &raw_bytes,
                &size_i32,
                &sha_hex,
            ],
        )?;
        let url = format!("/v2/media/{media_id}");
        Ok(MediaAssetMeta {
            media_id,
            markdown: format!("![diagram]({url})"),
            url,
            content_type: content_type.to_owned(),
            size_bytes: raw_bytes.len(),
            sha256: sha_hex,
        })
    }

    pub fn get_media_asset(&mut self, media_id: &str) -> Result<Option<(String, Vec<u8>)>> {
        if media_id.is_empty()
            || media_id.len() > 64
            || !media_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            || media_id.contains("..")
        {
            return Ok(None);
        }
        let row = self.client.query_opt(
            "SELECT content_type, bytes FROM public.codenexus_v2_media_assets WHERE media_id = $1",
            &[&media_id],
        )?;
        Ok(row.map(|r| (r.get(0), r.get(1))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_safe_raster_magic_bytes_and_blocks_svg_html() {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&[0u8; 16]);
        assert_eq!(detect_image_content_type(&png), Some("image/png"));

        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE0];
        jpg.extend_from_slice(&[0u8; 16]);
        assert_eq!(detect_image_content_type(&jpg), Some("image/jpeg"));

        let mut webp = b"RIFF\x24\x00\x00\x00WEBP".to_vec();
        webp.extend_from_slice(&[0u8; 8]);
        assert_eq!(detect_image_content_type(&webp), Some("image/webp"));

        let gif = b"GIF89a\x01\x00\x01\x00\x00\x00\x00";
        assert_eq!(detect_image_content_type(gif), Some("image/gif"));

        assert_eq!(
            detect_image_content_type(
                b"<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>"
            ),
            None
        );
        assert_eq!(
            detect_image_content_type(b"<html><body>xss</body></html>"),
            None
        );
    }
}
