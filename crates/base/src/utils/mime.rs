/// Returns the canonical supported image MIME type for a known image subtype.
#[must_use]
pub fn supported_image_mime(mime: &mime::Mime) -> Option<mime::Mime> {
    match mime.subtype() {
        mime::PNG => Some(mime::IMAGE_PNG),
        mime::JPEG => Some(mime::IMAGE_JPEG),
        mime::GIF => Some(mime::IMAGE_GIF),
        mime::BMP => Some(mime::IMAGE_BMP),
        _ => None,
    }
}

/// Returns a file extension for a clipboard/snippet MIME type.
#[must_use]
pub fn extension_for_mime(mime: &mime::Mime) -> &'static str {
    if mime.type_() == mime::TEXT {
        return "txt";
    }
    match mime.subtype() {
        mime::PNG => "png",
        mime::JPEG => "jpg",
        mime::GIF => "gif",
        mime::BMP => "bmp",
        _ => "bin",
    }
}
