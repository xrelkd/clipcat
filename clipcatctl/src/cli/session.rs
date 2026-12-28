use std::path::PathBuf;

use clipcat_base::ClipboardKind;
use clipcat_client::{Client, Clips as _, System, Watcher as _};
use clipcat_external_editor::ExternalEditor;
use snafu::ResultExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::{
    cli::{
        output::{
            self, ClearOutput, InsertOutput, InsertedItem, LengthOutput, ListReport, MarkOutput,
            OutputFormat, RemoveOutput, RenderJson, RenderText, TextLineReport, UpdateOutput,
            VersionOutput, WatcherStateReport,
        },
        parse_hex, tail,
    },
    config::Config,
    error::{self, Error},
};

pub struct Session {
    client: Client,
    preview_length: usize,
    show_source_prefix: bool,
    format: OutputFormat,
}

impl Session {
    pub async fn connect(config: &Config, format: OutputFormat) -> Result<Self, Error> {
        let access_token = config.access_token();
        let client = Client::builder()
            .grpc_endpoint(config.server_endpoint.clone())
            .access_token(access_token)
            .max_decoding_message_size(config.grpc_max_message_size)
            .build()
            .await?;
        Ok(Self {
            client,
            preview_length: config.preview_length,
            show_source_prefix: config.show_source_prefix,
            format,
        })
    }

    pub async fn print_version(
        &self,
        client_version: &str,
        long_version: &str,
    ) -> Result<i32, Error> {
        let server_version = self
            .client
            .get_version()
            .await
            .map_or_else(|_err| "unknown".to_string(), |version| version.to_string());
        let report = VersionOutput {
            client: client_version.to_owned(),
            server: server_version,
            long_version: long_version.to_owned(),
        };
        output::render(self.format, &report)?;
        Ok(0)
    }

    pub async fn list(&self, no_id: bool) -> Result<i32, Error> {
        let items = self.client.list(self.preview_length).await?;
        let report = ListReport {
            items,
            preview_length: self.preview_length,
            no_id,
            show_source_prefix: self.show_source_prefix,
        };
        output::render(self.format, &report)?;
        Ok(0)
    }

    pub async fn get(&self, id: Option<u64>) -> Result<i32, Error> {
        let entry = if let Some(id) = id {
            Some(self.client.get(id).await?)
        } else {
            let metadata = self
                .client
                .list(self.preview_length)
                .await?
                .into_iter()
                .find(|metadata| metadata.kind == ClipboardKind::Clipboard);
            match metadata {
                Some(metadata) => Some(self.client.get(metadata.id).await?),
                None => None,
            }
        };

        if matches!(self.format, OutputFormat::Json) {
            let Some(entry) = entry else {
                serde_json::Value::Null.print_json()?;
                return Ok(0);
            };
            output::clip_to_json_output(&entry).print_json()?;
            return Ok(0);
        }

        let data = entry.map_or_else(String::new, |entry| entry.preview_information(None));
        TextLineReport { line: data }.print_text()?;
        Ok(0)
    }

    pub async fn tail(&self, no_id: bool, lines: u64, follow: bool) -> Result<i32, Error> {
        tail::run(
            &self.client,
            tail::TailOptions {
                preview_length: self.preview_length,
                show_source_prefix: self.show_source_prefix,
                no_id,
                lines,
                follow,
                format: self.format,
            },
        )
        .await
    }

    pub async fn insert(&self, kinds: Vec<ClipboardKind>, data: &str) -> Result<i32, Error> {
        let mut inserted = Vec::new();
        for kind in normalize_kinds(kinds) {
            let id = self.client.insert(data.as_bytes(), mime::TEXT_PLAIN_UTF_8, kind).await?;
            inserted.push(InsertedItem {
                id: format!("{id:016x}"),
                kind: kind.as_str().to_ascii_lowercase(),
            });
        }
        output::render(self.format, &InsertOutput { inserted })?;
        Ok(0)
    }

    pub async fn load(
        &self,
        kinds: Vec<ClipboardKind>,
        file_path: Option<PathBuf>,
        mime: mime::Mime,
    ) -> Result<i32, Error> {
        let (data, mime) = load_file_or_read_stdin(file_path, mime).await?;
        let mut inserted = Vec::new();
        for kind in normalize_kinds(kinds) {
            let id = self.client.insert(&data, mime.clone(), kind).await?;
            inserted.push(InsertedItem {
                id: format!("{id:016x}"),
                kind: kind.as_str().to_ascii_lowercase(),
            });
        }
        output::render(self.format, &InsertOutput { inserted })?;
        Ok(0)
    }

    pub async fn save(
        &self,
        file_path: Option<PathBuf>,
        kind: ClipboardKind,
    ) -> Result<i32, Error> {
        let data = self.client.get_current_clip(kind).await?.encoded()?;
        save_file_or_write_stdout(file_path, data).await?;
        Ok(0)
    }

    pub async fn length(&self) -> Result<i32, Error> {
        let len = self.client.length().await?;
        output::render(self.format, &LengthOutput { length: len })?;
        Ok(0)
    }

    pub async fn remove(&self, ids: Vec<String>) -> Result<i32, Error> {
        let ids = parse_ids(ids);
        if ids.is_empty() {
            output::render(self.format, &RemoveOutput { removed: Vec::new() })?;
            return Ok(0);
        }
        let removed_ids: Vec<String> = ids.iter().map(|id| format!("{id:016x}")).collect();
        drop(self.client.batch_remove(&ids).await?);
        output::render(self.format, &RemoveOutput { removed: removed_ids })?;
        Ok(0)
    }

    pub async fn clear(&self) -> Result<i32, Error> {
        self.client.clear().await?;
        output::render(self.format, &ClearOutput { cleared: true })?;
        Ok(0)
    }

    pub async fn edit(&self, id: u64, editor: String) -> Result<i32, Error> {
        let data = self.client.get(id).await?;
        if data.is_utf8_string() {
            let editor = ExternalEditor::new(editor);
            let data =
                editor.execute(&data.as_utf8_string()).await.context(error::CallEditorSnafu)?;
            let (ok, new_id) =
                self.client.update(id, data.as_bytes(), mime::TEXT_PLAIN_UTF_8).await?;
            let report =
                UpdateOutput { ok, old_id: format!("{id:016x}"), new_id: format!("{new_id:016x}") };
            output::render(self.format, &report)?;
            let _ok = self.client.mark(new_id, ClipboardKind::Clipboard).await?;
        } else {
            let msg = format!(
                "{id:016x} is a {}, you could not edit with text editor",
                data.mime().essence_str()
            );
            if matches!(self.format, OutputFormat::Json) {
                return Err(Error::Operation { error: msg });
            }
            TextLineReport { line: msg }.print_text()?;
        }
        Ok(0)
    }

    pub async fn update(&self, id: u64, data: &str) -> Result<i32, Error> {
        let (ok, new_id) = self.client.update(id, data.as_bytes(), mime::TEXT_PLAIN_UTF_8).await?;
        let report =
            UpdateOutput { ok, old_id: format!("{id:016x}"), new_id: format!("{new_id:016x}") };
        output::render(self.format, &report)?;
        Ok(0)
    }

    pub async fn mark(&self, id: u64, kinds: Vec<ClipboardKind>) -> Result<i32, Error> {
        let mut marked = Vec::new();
        for kind in normalize_kinds(kinds) {
            if self.client.mark(id, kind).await? {
                marked.push(kind.as_str().to_ascii_lowercase());
            }
        }
        output::render(self.format, &MarkOutput { id: format!("{id:016x}"), marked })?;
        Ok(0)
    }

    pub async fn enable_watcher(&self) -> Result<i32, Error> {
        output::render(
            self.format,
            &WatcherStateReport { state: self.client.enable_watcher().await? },
        )?;
        Ok(0)
    }

    pub async fn disable_watcher(&self) -> Result<i32, Error> {
        output::render(
            self.format,
            &WatcherStateReport { state: self.client.disable_watcher().await? },
        )?;
        Ok(0)
    }

    pub async fn toggle_watcher(&self) -> Result<i32, Error> {
        output::render(
            self.format,
            &WatcherStateReport { state: self.client.toggle_watcher().await? },
        )?;
        Ok(0)
    }

    pub async fn get_watcher_state(&self) -> Result<i32, Error> {
        output::render(
            self.format,
            &WatcherStateReport { state: self.client.get_watcher_state().await? },
        )?;
        Ok(0)
    }
}

fn normalize_kinds(mut kinds: Vec<ClipboardKind>) -> Vec<ClipboardKind> {
    if kinds.is_empty() {
        kinds.push(ClipboardKind::Clipboard);
    } else {
        kinds.sort_unstable();
        kinds.dedup();
    }
    kinds
}

fn parse_ids(ids: Vec<String>) -> Vec<u64> {
    ids.into_iter()
        .filter_map(|id| match parse_hex(&id) {
            Ok(id) => Some(id),
            Err(err) => {
                eprintln!("Failed to parse ID {id}, error: {err}");
                None
            }
        })
        .collect()
}

async fn load_file_or_read_stdin(
    file_path: Option<PathBuf>,
    mime: mime::Mime,
) -> Result<(bytes::BytesMut, mime::Mime), Error> {
    let mut content = bytes::BytesMut::new();

    if let Some(file_path) = file_path {
        let mut file = tokio::fs::OpenOptions::new()
            .read(true)
            .open(&file_path)
            .await
            .context(error::ReadFileSnafu { filename: file_path.clone() })?;
        loop {
            let size = file
                .read_buf(&mut content)
                .await
                .context(error::ReadFileSnafu { filename: file_path.clone() })?;
            if size == 0 {
                break;
            }
        }
    } else {
        let mut file = tokio::io::stdin();
        loop {
            let size = file.read_buf(&mut content).await.context(error::ReadStdinSnafu)?;
            if size == 0 {
                break;
            }
        }
    }

    if mime.type_() == mime::TEXT {
        let _unused = simdutf8::basic::from_utf8(&content).context(error::CheckUtf8StringSnafu)?;
    }

    Ok((content, mime))
}

async fn save_file_or_write_stdout<Data>(
    file_path: Option<PathBuf>,
    data: Data,
) -> Result<(), Error>
where
    Data: AsRef<[u8]> + Send + Unpin,
{
    if let Some(file_path) = file_path {
        tokio::fs::write(&file_path, data)
            .await
            .context(error::ReadFileSnafu { filename: file_path.clone() })
    } else {
        tokio::io::stdout().write_all(data.as_ref()).await.context(error::WriteStdoutSnafu)
    }
}
