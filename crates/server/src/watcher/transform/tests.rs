use clipcat_base::ClipboardContent;

use super::{TextTransformer, TransformRule, default_url_tracking_denylist};

fn apply(rules: &[TransformRule], text: &str) -> String {
    TextTransformer::try_from_rules(rules).unwrap().apply_to_text(text.to_owned())
}

#[test]
fn trim_removes_whitespace() {
    assert_eq!(apply(&[TransformRule::Trim], "  hello \n"), "hello");
}

#[test]
fn normalize_line_endings_rewrites_crlf_and_cr() {
    assert_eq!(apply(&[TransformRule::NormalizeLineEndings], "a\r\nb\rc\n"), "a\nb\nc\n");
}

#[test]
fn normalize_line_endings_keeps_text_without_cr() {
    let text = "a\nb\n";
    assert_eq!(apply(&[TransformRule::NormalizeLineEndings], text), text);
}

#[test]
fn strip_url_tracking_params_removes_known_params() {
    let rules =
        [TransformRule::StripUrlTrackingParams { denylist: default_url_tracking_denylist() }];
    assert_eq!(
        apply(&rules, "https://example.com/path?utm_source=x&foo=1&fbclid=abc#frag"),
        "https://example.com/path?foo=1#frag"
    );
}

#[test]
fn strip_url_tracking_params_removes_all_tracking_params() {
    let rules =
        [TransformRule::StripUrlTrackingParams { denylist: default_url_tracking_denylist() }];
    assert_eq!(
        apply(&rules, "https://example.com/path?utm_source=x&fbclid=abc"),
        "https://example.com/path"
    );
}

#[test]
fn strip_url_tracking_params_keeps_non_url_text() {
    let rules =
        [TransformRule::StripUrlTrackingParams { denylist: default_url_tracking_denylist() }];
    let text = "not a url but has utm_source=x";
    assert_eq!(apply(&rules, text), text);
}

#[test]
fn strip_url_tracking_params_respects_custom_denylist_case_insensitive() {
    let rules = [TransformRule::StripUrlTrackingParams {
        denylist: vec!["MyParam".to_owned(), "foo_*".to_owned()],
    }];
    assert_eq!(
        apply(&rules, "https://example.com/?myparam=1&FOO_bar=2&keep=3"),
        "https://example.com/?keep=3"
    );
}

#[test]
fn strip_url_tracking_params_ignores_non_http_url() {
    let rules =
        [TransformRule::StripUrlTrackingParams { denylist: default_url_tracking_denylist() }];
    let text = "ftp://example.com/?utm_source=x";
    assert_eq!(apply(&rules, text), text);
}

#[test]
fn replace_regex_replaces_all_matches() {
    let rules =
        [TransformRule::ReplaceRegex { pattern: "foo".to_owned(), replacement: "bar".to_owned() }];
    assert_eq!(apply(&rules, "foo foo"), "bar bar");
}

#[test]
fn replace_regex_invalid_pattern_returns_error() {
    let err = TextTransformer::try_from_rules(&[TransformRule::ReplaceRegex {
        pattern: "(".to_owned(),
        replacement: String::new(),
    }])
    .unwrap_err();
    assert!(matches!(err, super::Error::ParseRegex { .. }));
}

#[test]
fn applies_rules_in_order() {
    let rules = vec![
        TransformRule::NormalizeLineEndings,
        TransformRule::Trim,
        TransformRule::ReplaceRegex { pattern: "\n".to_owned(), replacement: " ".to_owned() },
    ];
    assert_eq!(apply(&rules, "  a\r\nb  \r\n"), "a b");
}

#[test]
fn apply_skips_non_plaintext_content() {
    let transformer = TextTransformer::try_from_rules(&[TransformRule::Trim]).unwrap();
    let content = ClipboardContent::Image {
        width: 1,
        height: 1,
        bytes: bytes::Bytes::from_static(&[1, 2, 3]),
        mime: mime::IMAGE_PNG,
    };
    let result = transformer.apply(content.clone());
    assert_eq!(result, content);
}

#[test]
fn empty_rules_leave_text_unchanged() {
    let transformer = TextTransformer::try_from_rules(&[]).unwrap();
    assert!(transformer.is_empty());
    assert_eq!(transformer.apply_to_text("  keep  ".to_owned()), "  keep  ");
}
