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

    use crate::finder::FinderStream;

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

        let output = "203: abcde|АбВГД3|200あいうえお385";
        let v = d.parse_output(output.as_bytes());
        assert_eq!(v, &[203]);

        let output = "2:3:4:5";
        let v = d.parse_output(output.as_bytes());
        assert_eq!(v, &[2]);

        let output = "10: abcde\n2: АбВГД3020\n9:333\n7:30あいうえお38405\n1:323";
        let v = d.parse_output(output.as_bytes());
        assert_eq!(v, &[10, 2, 9, 7, 1]);
    }
}
