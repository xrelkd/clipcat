use clipcat_base::ClipEntryMetadata;

use crate::finder::FinderResult;

pub const ENTRY_SEPARATOR: &str = "\n";
pub const INDEX_SEPARATOR: char = ':';

pub trait FinderStream: Send + Sync {
    fn generate_input(&self, clips: &[ClipEntryMetadata]) -> String {
        clips
            .iter()
            .enumerate()
            .map(|(i, ClipEntryMetadata { preview, kind, .. })| {
                let prefix = if self.show_source_prefix() {
                    format!("{} ", kind.prefix())
                } else {
                    String::new()
                };
                format!("{i}{INDEX_SEPARATOR} {prefix}{preview}")
            })
            .collect::<Vec<_>>()
            .join(ENTRY_SEPARATOR)
    }

    fn parse_output(&self, data: &[u8]) -> Vec<usize> {
        String::from_utf8_lossy(data)
            .split(ENTRY_SEPARATOR)
            .filter_map(|entry| {
                entry.split(INDEX_SEPARATOR).next().and_then(|value| value.parse::<usize>().ok())
            })
            .collect()
    }

    fn parse_result(&self, data: &[u8], _exit_code: Option<i32>) -> FinderResult {
        let indices = self.parse_output(data);
        if indices.is_empty() { FinderResult::Cancel } else { FinderResult::Select(indices) }
    }

    fn set_extra_arguments(&mut self, _arguments: &[String]) {}

    fn set_line_length(&mut self, _line_length: usize) {}

    fn set_menu_length(&mut self, _menu_length: usize) {}

    fn set_show_source_prefix(&mut self, _show: bool) {}

    fn show_source_prefix(&self) -> bool { false }
}

#[cfg(test)]
mod tests {
    use clipcat_base::{ClipEntry, ClipboardKind};

    use crate::finder::{FinderResult, FinderStream};

    struct Dummy;
    impl FinderStream for Dummy {}

    #[test]
    fn test_generate_input() {
        const KIND: ClipboardKind = ClipboardKind::Clipboard;
        let d = Dummy;
        let clips = vec![];
        let v = d.generate_input(&clips);
        assert_eq!(v, "");

        let clips = vec![
            ClipEntry::from_string("abcde", KIND)
                .metadata(None, clipcat_base::ClipEntryCategory::Normal),
        ];
        let v = d.generate_input(&clips);
        assert_eq!(v, "0: abcde");

        let clips = vec![
            ClipEntry::from_string("abcde", KIND)
                .metadata(None, clipcat_base::ClipEntryCategory::Normal),
            ClipEntry::from_string("АбВГД", KIND)
                .metadata(None, clipcat_base::ClipEntryCategory::Normal),
            ClipEntry::from_string("あいうえお", KIND)
                .metadata(None, clipcat_base::ClipEntryCategory::Normal),
        ];

        let v = d.generate_input(&clips);
        assert_eq!(v, "0: abcde\n1: АбВГД\n2: あいうえお");

        let clips = vec![
            ClipEntry::from_string("春過ぎて 夏来にけらし 白妙の 衣ほすてふ 天の香具山", KIND)
                .metadata(None, clipcat_base::ClipEntryCategory::Normal),
            ClipEntry::from_string("過盡千帆皆不是，斜暉脈脈水悠悠。", KIND)
                .metadata(None, clipcat_base::ClipEntryCategory::Normal),
            ClipEntry::from_string("東京明期月良 夜入伊遊行如可", KIND)
                .metadata(None, clipcat_base::ClipEntryCategory::Normal),
            ClipEntry::from_string("서울 밝은 달밤에 밤늦도록 노니다가", KIND)
                .metadata(None, clipcat_base::ClipEntryCategory::Normal),
            ClipEntry::from_string(
                "Съешь же ещё этих мягких французских булок, да выпей чаю",
                KIND,
            )
            .metadata(None, clipcat_base::ClipEntryCategory::Normal),
            ClipEntry::from_string("Я помню чудное мгновенье: передо мной явилась ты", KIND)
                .metadata(None, clipcat_base::ClipEntryCategory::Normal),
        ];

        let v = d.generate_input(&clips);
        let expected = [
            "0: 春過ぎて 夏来にけらし 白妙の 衣ほすてふ 天の香具山",
            "1: 過盡千帆皆不是，斜暉脈脈水悠悠。",
            "2: 東京明期月良 夜入伊遊行如可",
            "3: 서울 밝은 달밤에 밤늦도록 노니다가",
            "4: Съешь же ещё этих мягких французских булок, да выпей чаю",
            "5: Я помню чудное мгновенье: передо мной явилась ты",
        ]
        .join("\n");
        assert_eq!(v, expected);
    }

    #[test]
    fn test_parse_output() {
        let d = Dummy;
        let output = "";
        let v = d.parse_output(output.as_bytes());
        assert!(v.is_empty(), "expected empty parse output: {v:?}");

        let output = ":";
        let v = d.parse_output(output.as_bytes());
        assert!(v.is_empty(), "expected empty parse output: {v:?}");

        let output = "::::::::";
        let v = d.parse_output(output.as_bytes());
        assert!(v.is_empty(), "expected empty parse output: {v:?}");

        let output = "\n\n\n\n\n";
        let v = d.parse_output(output.as_bytes());
        assert!(v.is_empty(), "expected empty parse output: {v:?}");

        let output = "9\n3\n0\n4\n1\n";
        let v = d.parse_output(output.as_bytes());
        assert_eq!(v, &[9, 3, 0, 4, 1]);

        let output = "203: 過盡千帆皆不是 | Я помню чудное мгновенье | 春過ぎて 夏来にけらし | \
                      서울 밝은 달밤에 | 385";
        let v = d.parse_output(output.as_bytes());
        assert_eq!(v, &[203]);

        let output = "2: 春過ぎて: 過盡千帆皆不是: Я помню чудное мгновенье: 서울 밝은 달밤에";
        let v = d.parse_output(output.as_bytes());
        assert_eq!(v, &[2]);

        let output = "10: Съешь же ещё этих мягких французских булок, да выпей чаю · \
                      過盡千帆皆不是\n2: 春過ぎて 夏来にけらし · 서울 밝은 달밤에 3020\n9: \
                      東京明期月良 · Я помню чудное мгновенье: 333\n7: 過盡千帆皆不是 · \
                      夜入伊遊行如可 · 38405\n1: 서울 밝은 달밤에 밤늦도록 노니다가 · 春過ぎて 323";
        let v = d.parse_output(output.as_bytes());
        assert_eq!(v, &[10, 2, 9, 7, 1]);

        let output = "19: 東京明期月良 · Я помню чудное мгновенье\n93: 夜入伊遊行如可 · \
                      過盡千帆皆不是\n14: 서울 밝은 달밤에 · 春過ぎて 夏来にけらし\n16: 30 Съешь \
                      же ещё этих мягких французских булок, да выпей чаю\n51: 879 過盡千帆皆不是 \
                      · 서울 밝은 달밤에";
        let v = d.parse_output(output.as_bytes());
        assert_eq!(v, &[19, 93, 14, 16, 51]);
    }

    #[test]
    fn test_parse_result() {
        let d = Dummy;

        for cancel_output in [
            "",
            ":",
            "::::::::",
            "\n\n\n\n\n",
            "過盡千帆皆不是 | Я помню чудное мгновенье | 春過ぎて 夏来にけらし | 서울 밝은 달밤에",
        ] {
            let res = d.parse_result(cancel_output.as_bytes(), Some(1));
            assert_eq!(res, FinderResult::Cancel, "expected Cancel for: {cancel_output:?}");
        }

        let single_mixed = "203: 過盡千帆皆不是 | Я помню чудное мгновенье | 春過ぎて \
                            夏来にけらし | 서울 밝은 달밤에 | 385";
        assert_eq!(
            d.parse_result(single_mixed.as_bytes(), Some(0)),
            FinderResult::Select(vec![203])
        );

        let multi_mixed = "10: Съешь же ещё этих мягких французских булок, да выпей чаю · \
                           過盡千帆皆不是\n2: 春過ぎて 夏来にけらし · 서울 밝은 달밤에 3020\n9: \
                           東京明期月良 · Я помню чудное мгновенье: 333\n7: 過盡千帆皆不是 · \
                           夜入伊遊行如可 · 38405\n1: 서울 밝은 달밤에 밤늦도록 노니다가 · \
                           春過ぎて 323";
        assert_eq!(
            d.parse_result(multi_mixed.as_bytes(), None),
            FinderResult::Select(vec![10, 2, 9, 7, 1])
        );
    }
}
