//! Media rules at the trust boundary: allowed types, size limit, content sniffing.

use crate::manifest::MediaFile;
use sha2::{Digest, Sha256};

pub const MAX_MEDIA_BYTES: u64 = 10 * 1024 * 1024;
pub const ALLOWED_MIME: [&str; 5] = [
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/gif",
    "image/svg+xml",
];

#[derive(thiserror::Error, Debug, PartialEq, Eq)]
pub enum MediaError {
    #[error("file is empty")]
    Empty,
    #[error("file is {size} bytes; the limit is {limit}")]
    TooLarge { size: u64, limit: u64 },
    #[error("unsupported file content; allowed: PNG, JPEG, WebP, GIF, SVG")]
    Unsupported,
    #[error("extension .{extension} does not match the detected type {mime}")]
    ExtensionMismatch { extension: String, mime: String },
    #[error("SVG files with scripts are not accepted")]
    ActiveContent,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Detects the type from the content itself; the client-declared type is never trusted.
pub fn sniff_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(1024)]);
    let head = head.trim_start_matches('\u{feff}').trim_start();
    if head.starts_with("<svg") || (head.starts_with("<?xml") && head.contains("<svg")) {
        return Some("image/svg+xml");
    }
    None
}

fn extensions_for(mime: &str) -> &'static [&'static str] {
    match mime {
        "image/png" => &["png"],
        "image/jpeg" => &["jpg", "jpeg"],
        "image/webp" => &["webp"],
        "image/gif" => &["gif"],
        "image/svg+xml" => &["svg"],
        _ => &[],
    }
}

/// Validates an upload or imported file and returns its manifest entry.
pub fn inspect(name: &str, bytes: &[u8]) -> Result<MediaFile, MediaError> {
    if bytes.is_empty() {
        return Err(MediaError::Empty);
    }
    let size = bytes.len() as u64;
    if size > MAX_MEDIA_BYTES {
        return Err(MediaError::TooLarge {
            size,
            limit: MAX_MEDIA_BYTES,
        });
    }
    let mime = sniff_mime(bytes).ok_or(MediaError::Unsupported)?;
    if let Some((_, extension)) = name.rsplit_once('.') {
        let extension = extension.to_ascii_lowercase();
        if !extensions_for(mime).contains(&extension.as_str()) {
            return Err(MediaError::ExtensionMismatch {
                extension,
                mime: mime.to_string(),
            });
        }
    }
    if mime == "image/svg+xml" {
        let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
        if text.contains("<script") || text.contains("javascript:") {
            return Err(MediaError::ActiveContent);
        }
    }
    // Display name only: strip any directory part a client may have sent.
    let display = name.rsplit(['/', '\\']).next().unwrap_or(name);
    Ok(MediaFile {
        sha256: sha256_hex(bytes),
        mime: mime.to_string(),
        size,
        name: display.chars().take(120).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_content_not_extension() {
        let png = b"\x89PNG\r\n\x1a\nrest";
        assert_eq!(inspect("a.png", png).unwrap().mime, "image/png");
        assert!(matches!(
            inspect("a.jpg", png),
            Err(MediaError::ExtensionMismatch { .. })
        ));
        assert_eq!(inspect("a.exe", b"MZ..."), Err(MediaError::Unsupported));
    }

    #[test]
    fn rejects_scripted_svg_and_path_names() {
        assert_eq!(
            inspect("x.svg", b"<svg><script>1</script></svg>"),
            Err(MediaError::ActiveContent)
        );
        let file = inspect(
            "../../etc/x.svg",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>",
        )
        .unwrap();
        assert_eq!(file.name, "x.svg");
        assert_eq!(file.file_name(), format!("{}.svg", file.sha256));
    }
}
