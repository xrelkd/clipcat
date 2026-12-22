use std::path::{Path, PathBuf};

use bytes::Bytes;
use clipcat_base::ClipboardContent;

const URI_LIST_MIME: &str = "text/uri-list";

#[must_use]
pub fn is_uri_list_mime(mime: &mime::Mime) -> bool {
    mime.essence_str().eq_ignore_ascii_case(URI_LIST_MIME)
}

#[must_use]
pub fn resolve_text_content(mime: &mime::Mime, text: &str) -> ClipboardContent {
    if is_uri_list_mime(mime)
        && let Some(image) = resolve_image_from_uri_list(text)
    {
        image
    } else {
        ClipboardContent::Plaintext(text.to_owned())
    }
}

#[must_use]
pub fn resolve_image_from_uri_list(text: &str) -> Option<ClipboardContent> {
    for line in text.lines() {
        let line = line.trim_end_matches('\r').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        let Some(path) = file_uri_to_path(line) else {
            continue;
        };
        if let Some(content) = load_image_file(&path) {
            return Some(content);
        }
    }
    None
}

fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    if !rest.starts_with('/') {
        return None;
    }
    let decoded = percent_decode(rest)?;
    Some(PathBuf::from(decoded))
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = hex_value(*bytes.get(i + 1)?)?;
            let lo = hex_value(*bytes.get(i + 2)?)?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

const fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn load_image_file(path: &Path) -> Option<ClipboardContent> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.is_empty() {
        return None;
    }

    let format =
        image::ImageFormat::from_path(path).ok().or_else(|| image::guess_format(&bytes).ok())?;
    if format == image::ImageFormat::Png {
        return Some(ClipboardContent::Image {
            width: 0,
            height: 0,
            bytes: Bytes::from(bytes),
            mime: mime::IMAGE_PNG,
        });
    }

    let image = image::load_from_memory_with_format(&bytes, format).ok()?;
    let mut png_bytes = Vec::new();
    image.write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png).ok()?;
    Some(ClipboardContent::Image {
        width: 0,
        height: 0,
        bytes: Bytes::from(png_bytes),
        mime: mime::IMAGE_PNG,
    })
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::{Path, PathBuf},
        process,
        time::{SystemTime, UNIX_EPOCH},
    };

    use clipcat_base::ClipboardContent;

    use super::{resolve_image_from_uri_list, resolve_text_content};

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("clipcat-{name}-{}-{nanos}", process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_test_png(path: &Path) {
        let img = image::RgbaImage::from_pixel(2, 1, image::Rgba([255, 0, 0, 255]));
        img.save(path).unwrap();
    }

    #[test]
    fn resolves_file_uri_list_to_png_image() {
        let dir = temp_dir("uri-list-png");
        let path = dir.join("test image.png");
        write_test_png(&path);

        let encoded = path.to_string_lossy().replace(' ', "%20");
        let text = format!("# comment\r\n\r\nfile://{encoded}\r\n");
        let content = resolve_image_from_uri_list(&text).unwrap();
        match content {
            ClipboardContent::Image { width, height, bytes, mime } => {
                assert_eq!(width, 0);
                assert_eq!(height, 0);
                assert!(!bytes.is_empty());
                assert_eq!(mime, mime::IMAGE_PNG);
                let format = image::guess_format(&bytes).unwrap();
                assert_eq!(format, image::ImageFormat::Png);
            }
            ClipboardContent::Plaintext(_) => panic!("expected image content"),
        }

        drop(fs::remove_file(&path));
        drop(fs::remove_dir(&dir));
    }

    #[test]
    fn ignores_non_image_file_uri() {
        let dir = temp_dir("uri-list-text");
        let path = dir.join("note.txt");
        fs::write(&path, "hello").unwrap();

        let text = format!("file://{}\n", path.to_string_lossy());
        assert!(resolve_image_from_uri_list(&text).is_none());

        drop(fs::remove_file(&path));
        drop(fs::remove_dir(&dir));
    }

    #[test]
    fn ignores_non_file_uri_scheme() {
        let text = "https://example.com/image.png\n";
        assert!(resolve_image_from_uri_list(text).is_none());
    }

    #[test]
    fn resolve_text_content_keeps_plain_text_for_non_uri_list_mime() {
        let mime = mime::TEXT_PLAIN_UTF_8;
        let content = resolve_text_content(&mime, "hello");
        assert_eq!(content, ClipboardContent::Plaintext("hello".to_owned()));
    }

    #[test]
    fn resolve_text_content_falls_back_when_uri_list_target_is_not_image() {
        let dir = temp_dir("uri-list-fallback");
        let path = dir.join("note.txt");
        fs::write(&path, "hello").unwrap();

        let uri_list = format!("file://{}\n", path.to_string_lossy());
        let mime: mime::Mime = "text/uri-list".parse().unwrap();
        let content = resolve_text_content(&mime, &uri_list);
        assert_eq!(content, ClipboardContent::Plaintext(uri_list));

        drop(fs::remove_file(&path));
        drop(fs::remove_dir(&dir));
    }

    #[test]
    fn resolve_text_content_resolves_uri_list_image() {
        let dir = temp_dir("uri-list-resolve");
        let path = dir.join("image.png");
        write_test_png(&path);

        let uri_list = format!("file://{}\n", path.to_string_lossy());
        let uri_mime: mime::Mime = "text/uri-list".parse().unwrap();
        let content = resolve_text_content(&uri_mime, &uri_list);
        match content {
            ClipboardContent::Image { bytes, mime, .. } => {
                assert_eq!(mime, mime::IMAGE_PNG);
                let format = image::guess_format(&bytes).unwrap();
                assert_eq!(format, image::ImageFormat::Png);
            }
            ClipboardContent::Plaintext(_) => panic!("expected image content"),
        }

        drop(fs::remove_file(&path));
        drop(fs::remove_dir(&dir));
    }
}
