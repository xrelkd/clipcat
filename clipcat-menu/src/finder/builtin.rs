use std::io::Cursor;

use clipcat_base::ClipEntryMetadata;
use skim::{
    Skim,
    prelude::{SkimItemReader, SkimOptionsBuilder},
};
use snafu::ResultExt;

use crate::finder::{
    FinderError, FinderStream, SelectionMode, error, finder_stream::ENTRY_SEPARATOR,
};

#[derive(Clone, Copy, Debug, Default)]
pub struct BuiltinFinder;

impl BuiltinFinder {
    pub const fn new() -> Self { Self }

    pub async fn select(
        &self,
        clips: &[ClipEntryMetadata],
        selection_mode: SelectionMode,
    ) -> Result<Vec<usize>, FinderError> {
        let input = self.generate_input(clips);

        let output = tokio::task::spawn_blocking(move || {
            let multi = match selection_mode {
                SelectionMode::Single => false,
                SelectionMode::Multiple => true,
            };
            let options = SkimOptionsBuilder::default()
                .height("100%".to_string())
                .multi(multi)
                .build()
                .map_err(|err| FinderError::BuildBuiltinFinderOptions {
                    message: err.to_string(),
                })?;

            let item_reader = SkimItemReader::default();
            let items = item_reader.of_bufread(Cursor::new(input));

            // `run_with` would read and show items from the stream
            let selected_items = Skim::run_with(options, Some(items))
                .map(|out| out.selected_items)
                .unwrap_or_default();

            Ok::<String, FinderError>(
                selected_items
                    .iter()
                    .map(|item| item.text())
                    .collect::<Vec<_>>()
                    .join(ENTRY_SEPARATOR),
            )
        })
        .await
        .context(error::JoinTaskSnafu)??;

        Ok(self.parse_output(output.as_bytes()))
    }
}

impl FinderStream for BuiltinFinder {}
