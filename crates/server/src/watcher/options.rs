use std::collections::HashSet;

use clipcat_base::{ClipFilter, ClipboardKind};
use snafu::Snafu;

use crate::watcher::{TextTransformer, TransformRule};

#[expect(clippy::struct_excessive_bools, reason = "Option struct intentionally has many bools")]
#[derive(Clone, Debug)]
pub struct Options {
    pub enable_clipboard: bool,

    pub enable_primary: bool,

    pub enable_secondary: bool,

    pub capture_image: bool,

    pub preserve_last_content_on_unavailable: bool,

    pub filter_text_min_length: usize,

    pub filter_text_max_length: usize,

    pub filter_image_max_size: usize,

    pub denied_text_regex_patterns: HashSet<String>,

    pub sensitive_mime_types: HashSet<String>,

    pub transforms: Vec<TransformRule>,
}

impl Options {
    /// # Errors
    pub fn generate_clip_filter(&self) -> Result<ClipFilter, Error> {
        let mut filter = ClipFilter::new();
        filter.set_text_min_length(self.filter_text_min_length);
        filter.set_text_max_length(self.filter_text_max_length);
        filter.set_image_max_size(self.filter_image_max_size);
        filter.deny_image(!self.capture_image);
        filter.set_regex_patterns(regex::RegexSet::new(&self.denied_text_regex_patterns)?);
        filter.add_sensitive_atoms(self.sensitive_mime_types.clone());
        Ok(filter)
    }

    /// # Errors
    pub fn generate_text_transformer(&self) -> Result<TextTransformer, Error> {
        Ok(TextTransformer::try_from_rules(&self.transforms)?)
    }

    #[must_use]
    pub fn clipboard_kinds(&self) -> Vec<ClipboardKind> {
        let mut kinds = Vec::with_capacity(ClipboardKind::MAX_LENGTH);
        if self.enable_clipboard {
            kinds.push(ClipboardKind::Clipboard);
        }
        if self.enable_primary {
            kinds.push(ClipboardKind::Primary);
        }
        if self.enable_secondary {
            kinds.push(ClipboardKind::Secondary);
        }
        kinds
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            enable_clipboard: true,
            enable_primary: true,
            enable_secondary: false,
            capture_image: true,
            preserve_last_content_on_unavailable: false,
            filter_text_min_length: 1,
            filter_text_max_length: 5 * (1 << 20),
            // 5 MiB
            filter_image_max_size: 5 * (1 << 20),
            denied_text_regex_patterns: HashSet::new(),
            sensitive_mime_types: HashSet::new(),
            transforms: Vec::new(),
        }
    }
}

impl Options {
    #[inline]
    pub(crate) fn get_enable_kinds(&self) -> [bool; ClipboardKind::MAX_LENGTH] {
        let mut kinds = [false; ClipboardKind::MAX_LENGTH];
        if self.enable_clipboard {
            kinds[usize::from(ClipboardKind::Clipboard)] = true;
        }
        if self.enable_primary {
            kinds[usize::from(ClipboardKind::Primary)] = true;
        }
        if kinds.iter().all(|x| !x) {
            tracing::warn!("Both clipboard and primary are not watched");
        }
        kinds
    }
}

#[derive(Debug, Snafu)]
#[snafu(visibility(pub))]
pub enum Error {
    #[snafu(display("Failed to parse regular expression, error: {error}"))]
    ParseRegularExpressions { error: regex::Error },

    #[snafu(display("{source}"))]
    Transform { source: crate::watcher::ClipboardTransformError },
}

impl From<regex::Error> for Error {
    fn from(error: regex::Error) -> Self { Self::ParseRegularExpressions { error } }
}

impl From<crate::watcher::ClipboardTransformError> for Error {
    fn from(source: crate::watcher::ClipboardTransformError) -> Self { Self::Transform { source } }
}

#[cfg(test)]
mod tests {
    use super::Options;

    #[test]
    fn default_values_are_expected() {
        let opts = Options::default();
        assert!(opts.enable_clipboard);
        assert!(opts.enable_primary);
        assert!(!opts.enable_secondary);
        assert!(opts.capture_image);
        assert!(!opts.preserve_last_content_on_unavailable);
        assert_eq!(opts.filter_text_min_length, 1);
        assert_eq!(opts.filter_text_max_length, 5 * (1 << 20));
        assert_eq!(opts.filter_image_max_size, 5 * (1 << 20));
        assert!(opts.denied_text_regex_patterns.is_empty());
        assert!(opts.sensitive_mime_types.is_empty());
        assert_eq!(opts.transforms, Vec::<crate::watcher::TransformRule>::new());
    }

    #[test]
    fn clipboard_kinds_respects_enabled_flags() {
        let opts = Options {
            enable_clipboard: false,
            enable_primary: true,
            enable_secondary: true,
            ..Options::default()
        };
        let kinds = opts.clipboard_kinds();
        assert_eq!(
            kinds,
            vec![clipcat_base::ClipboardKind::Primary, clipcat_base::ClipboardKind::Secondary]
        );
    }

    #[test]
    fn get_enable_kinds_maps_clipboard_and_primary() {
        let opts = Options {
            enable_clipboard: true,
            enable_primary: false,
            enable_secondary: true,
            ..Options::default()
        };
        let kinds = opts.get_enable_kinds();
        assert!(kinds[usize::from(clipcat_base::ClipboardKind::Clipboard)]);
        assert!(!kinds[usize::from(clipcat_base::ClipboardKind::Primary)]);
        assert!(!kinds[usize::from(clipcat_base::ClipboardKind::Secondary)]);
    }

    #[test]
    fn get_enable_kinds_all_false_when_both_primary_and_clipboard_disabled() {
        let opts = Options {
            enable_clipboard: false,
            enable_primary: false,
            enable_secondary: true,
            ..Options::default()
        };
        let kinds = opts.get_enable_kinds();
        assert!(kinds.iter().all(|enabled| !enabled));
    }

    #[test]
    fn generate_clip_filter_rejects_invalid_regex() {
        let mut opts = Options::default();
        let _unused = opts.denied_text_regex_patterns.insert("(".to_owned());
        let err = opts.generate_clip_filter().unwrap_err();
        assert!(matches!(err, super::Error::ParseRegularExpressions { .. }));
    }

    #[test]
    fn generate_clip_filter_accepts_valid_configuration() {
        let mut opts = Options::default();
        let _unused = opts.denied_text_regex_patterns.insert("^secret".to_owned());
        let _unused = opts.sensitive_mime_types.insert("x-kde-passwordManagerHint".to_owned());
        assert!(opts.generate_clip_filter().is_ok());
    }
}
