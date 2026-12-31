use std::io;

use clipcat_base::{ClipEntryMetadata, ClipboardWatcherState};
use serde::Serialize;
use snafu::ResultExt;
use time::format_description::well_known::Rfc3339;

use crate::error::{self, Error};

pub trait RenderJson {
    fn write_json<W: io::Write>(&self, out: &mut W) -> Result<(), Error>;

    fn print_json(&self) -> Result<(), Error> {
        let mut out = io::stdout().lock();
        self.write_json(&mut out)
    }
}

impl<T: Serialize + ?Sized> RenderJson for T {
    fn write_json<W: io::Write>(&self, out: &mut W) -> Result<(), Error> {
        serde_json::to_writer(&mut *out, self).context(error::SerializeJsonSnafu)?;
        out.write_all(b"\n").context(error::WriteStdoutSnafu)?;
        Ok(())
    }
}

pub trait RenderText {
    fn write_text<W: io::Write>(&self, out: &mut W) -> Result<(), Error>;

    fn print_text(&self) -> Result<(), Error> {
        let mut out = io::stdout().lock();
        self.write_text(&mut out)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutputFormat {
    Text,
    Json,
}

pub fn render<T>(format: OutputFormat, report: &T) -> Result<(), Error>
where
    T: RenderJson + RenderText,
{
    let mut out = io::stdout().lock();
    match format {
        OutputFormat::Json => report.write_json(&mut out),
        OutputFormat::Text => report.write_text(&mut out),
    }
}

#[derive(Serialize)]
pub struct VersionOutput {
    pub client: String,
    pub server: String,
    #[serde(skip)]
    pub long_version: String,
}

impl RenderText for VersionOutput {
    fn write_text<W: io::Write>(&self, out: &mut W) -> Result<(), Error> {
        out.write_all(self.long_version.as_bytes()).context(error::WriteStdoutSnafu)?;
        let info = format!("Client Version: {}\nServer Version: {}\n", self.client, self.server);
        out.write_all(info.as_bytes()).context(error::WriteStdoutSnafu)?;
        Ok(())
    }
}

#[derive(Serialize)]
pub struct ListItem {
    pub id: String,
    pub kind: String,
    pub mime: String,
    pub preview: String,
    pub timestamp: String,
    pub is_snippet: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snippet_name: Option<String>,
}

pub struct ListReport {
    pub items: Vec<ClipEntryMetadata>,
    pub preview_length: usize,
    pub no_id: bool,
    pub show_source_prefix: bool,
}

impl RenderJson for ListReport {
    fn write_json<W: io::Write>(&self, out: &mut W) -> Result<(), Error> {
        let items: Vec<ListItem> = self.items.iter().map(metadata_to_json).collect();
        serde_json::to_writer(&mut *out, &items).context(error::SerializeJsonSnafu)?;
        out.write_all(b"\n").context(error::WriteStdoutSnafu)?;
        Ok(())
    }
}

impl RenderText for ListReport {
    fn write_text<W: io::Write>(&self, out: &mut W) -> Result<(), Error> {
        let _ = self.preview_length;
        for metadata in &self.items {
            let line = format_metadata_line(metadata, self.no_id, self.show_source_prefix);
            out.write_all(line.as_bytes()).context(error::WriteStdoutSnafu)?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct LengthOutput {
    pub length: usize,
}

impl RenderText for LengthOutput {
    fn write_text<W: io::Write>(&self, out: &mut W) -> Result<(), Error> {
        writeln!(out, "{}", self.length).context(error::WriteStdoutSnafu)?;
        Ok(())
    }
}

#[derive(Serialize)]
pub struct WatcherStateOutput {
    pub watcher_state: String,
}

pub struct WatcherStateReport {
    pub state: ClipboardWatcherState,
}

impl RenderJson for WatcherStateReport {
    fn write_json<W: io::Write>(&self, out: &mut W) -> Result<(), Error> {
        let watcher_state = match self.state {
            ClipboardWatcherState::Enabled => "enabled",
            ClipboardWatcherState::Disabled => "disabled",
        };
        WatcherStateOutput { watcher_state: watcher_state.to_owned() }.write_json(out)
    }
}

impl RenderText for WatcherStateReport {
    fn write_text<W: io::Write>(&self, out: &mut W) -> Result<(), Error> {
        let project_name = clipcat_base::PROJECT_NAME_WITH_INITIAL_CAPITAL;
        let msg = match self.state {
            ClipboardWatcherState::Enabled => format!("{project_name} is watching clipboard."),
            ClipboardWatcherState::Disabled => format!("{project_name} is not watching clipboard."),
        };
        writeln!(out, "{msg}").context(error::WriteStdoutSnafu)?;
        Ok(())
    }
}

#[derive(Serialize)]
pub struct InsertedItem {
    pub id: String,
    pub kind: String,
}

#[derive(Serialize)]
pub struct InsertOutput {
    pub inserted: Vec<InsertedItem>,
}

impl RenderText for InsertOutput {
    fn write_text<W: io::Write>(&self, _out: &mut W) -> Result<(), Error> { Ok(()) }
}

#[derive(Serialize)]
pub struct UpdateOutput {
    pub ok: bool,
    pub old_id: String,
    pub new_id: String,
}

impl RenderText for UpdateOutput {
    fn write_text<W: io::Write>(&self, out: &mut W) -> Result<(), Error> {
        if self.ok {
            writeln!(out, "{}", self.new_id).context(error::WriteStdoutSnafu)?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct MarkOutput {
    pub id: String,
    pub marked: Vec<String>,
}

impl RenderText for MarkOutput {
    fn write_text<W: io::Write>(&self, out: &mut W) -> Result<(), Error> {
        for kind in &self.marked {
            writeln!(out, "Ok ({kind})").context(error::WriteStdoutSnafu)?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct RemoveOutput {
    pub removed: Vec<String>,
}

impl RenderText for RemoveOutput {
    fn write_text<W: io::Write>(&self, out: &mut W) -> Result<(), Error> {
        if self.removed.is_empty() {
            writeln!(out, "Nothing is removed").context(error::WriteStdoutSnafu)?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct ClearOutput {
    pub cleared: bool,
}

impl RenderText for ClearOutput {
    fn write_text<W: io::Write>(&self, _out: &mut W) -> Result<(), Error> { Ok(()) }
}

#[derive(Serialize)]
pub struct GetOutput {
    pub id: String,
    pub kind: String,
    pub mime: String,
    pub timestamp: String,
    pub content: GetContentOutput,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum GetContentOutput {
    Text { text: String },
    Image { width: usize, height: usize, size_bytes: usize, mime: String },
}

#[derive(Serialize)]
pub struct DoctorServerReport {
    pub reachable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watcher_state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clip_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Serialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "diagnostic report DTO; bool fields map directly to JSON/text output"
)]
pub struct DoctorReport {
    pub ok: bool,
    pub client_version: String,
    pub config_path: String,
    pub config_exists: bool,
    pub server_endpoint: String,
    pub access_token_configured: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_token_file_path: Option<String>,
    pub grpc_max_message_size: usize,
    pub preview_length: usize,
    pub show_source_prefix: bool,
    pub server: DoctorServerReport,
}

impl RenderText for DoctorReport {
    fn write_text<W: io::Write>(&self, out: &mut W) -> Result<(), Error> {
        let lines = [
            format!("ok: {}", self.ok),
            format!("client_version: {}", self.client_version),
            format!("config_path: {}", self.config_path),
            format!("config_exists: {}", self.config_exists),
            format!("server_endpoint: {}", self.server_endpoint),
            format!("access_token_configured: {}", self.access_token_configured),
            format!(
                "access_token_file_path: {}",
                self.access_token_file_path.as_deref().unwrap_or("(none)"),
            ),
            format!("grpc_max_message_size: {}", self.grpc_max_message_size),
            format!("preview_length: {}", self.preview_length),
            format!("show_source_prefix: {}", self.show_source_prefix),
            format!("server_reachable: {}", self.server.reachable),
            format!("server_version: {}", self.server.version.as_deref().unwrap_or("(unknown)")),
            format!(
                "watcher_state: {}",
                self.server.watcher_state.as_deref().unwrap_or("(unknown)"),
            ),
            format!(
                "clip_count: {}",
                self.server.clip_count.map_or_else(|| "(unknown)".to_owned(), |n| n.to_string()),
            ),
            format!("server_error: {}", self.server.error.as_deref().unwrap_or("(none)")),
        ];
        for line in lines {
            writeln!(out, "{line}").context(error::WriteStdoutSnafu)?;
        }
        Ok(())
    }
}

pub struct TextLineReport {
    pub line: String,
}

impl RenderText for TextLineReport {
    fn write_text<W: io::Write>(&self, out: &mut W) -> Result<(), Error> {
        writeln!(out, "{}", self.line).context(error::WriteStdoutSnafu)?;
        Ok(())
    }
}

pub fn format_timestamp(ts: &time::OffsetDateTime) -> String {
    ts.format(&Rfc3339).unwrap_or_else(|_| ts.to_string())
}

pub fn metadata_to_json(metadata: &ClipEntryMetadata) -> ListItem {
    ListItem {
        id: format!("{:016x}", metadata.id),
        kind: metadata.kind.as_str().to_ascii_lowercase(),
        mime: metadata.mime.to_string(),
        preview: metadata.preview.clone(),
        timestamp: format_timestamp(&metadata.timestamp),
        is_snippet: metadata.category.is_snippet(),
        snippet_name: metadata.snippet().map(|s| s.name.clone()),
    }
}

pub fn format_metadata_line(
    metadata: &ClipEntryMetadata,
    no_id: bool,
    show_source_prefix: bool,
) -> String {
    let ClipEntryMetadata { id, preview, kind, .. } = metadata;
    let prefix = if show_source_prefix { format!("{} ", kind.prefix()) } else { String::new() };
    if no_id { format!("{prefix}{preview}\n") } else { format!("{id:016x}: {prefix}{preview}\n") }
}

pub fn clip_to_json_output(entry: &clipcat_base::ClipEntry) -> GetOutput {
    let content = if entry.is_utf8_string() {
        GetContentOutput::Text { text: entry.as_utf8_string() }
    } else {
        let (width, height, size_bytes) = match entry.as_ref() {
            clipcat_base::ClipboardContent::Image { width, height, bytes, .. } => {
                (*width, *height, bytes.len())
            }
            clipcat_base::ClipboardContent::Plaintext(text) => (0, 0, text.len()),
        };
        GetContentOutput::Image { width, height, size_bytes, mime: entry.mime().to_string() }
    };
    GetOutput {
        id: format!("{:016x}", entry.id()),
        kind: entry
            .metadata(None, clipcat_base::ClipEntryCategory::Normal)
            .kind
            .as_str()
            .to_ascii_lowercase(),
        mime: entry.mime().to_string(),
        timestamp: format_timestamp(&entry.timestamp()),
        content,
    }
}
