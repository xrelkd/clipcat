use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use clipcat_base::{ClipEntry, SnippetSourceKind};
use notify::{RecursiveMode, Watcher};
use snafu::ResultExt;
use time::OffsetDateTime;
use tokio::{
    io::AsyncWriteExt,
    sync::{RwLock, broadcast},
};

use super::event_handler::EventHandler;
use crate::{config, error, error::Error};

#[derive(Clone, Debug)]
pub struct SnippetRecord {
    pub name: String,
    pub path: Option<PathBuf>,
    pub writable: bool,
    pub source_kind: SnippetSourceKind,
}

pub(super) struct SnippetManagerInner {
    configs: Vec<config::SnippetConfig>,
    managed_dir: PathBuf,
    records: RwLock<HashMap<u64, SnippetRecord>>,
    event_sender: broadcast::Sender<super::SnippetWatcherEvent>,
    _watcher: notify::RecommendedWatcher,
}

impl SnippetManagerInner {
    pub(super) async fn start(
        configs: &[config::SnippetConfig],
        managed_dir: PathBuf,
    ) -> Result<Self, Error> {
        tokio::fs::create_dir_all(&managed_dir)
            .await
            .context(error::CreateManagedSnippetDirectorySnafu { path: managed_dir.clone() })?;

        let mut file_path_to_id: HashMap<PathBuf, u64> = HashMap::new();
        let mut watch_paths: Vec<PathBuf> = Vec::new();
        for config in configs {
            match config {
                config::SnippetConfig::File { path, .. }
                | config::SnippetConfig::Directory { path, .. } => watch_paths.push(path.clone()),
                config::SnippetConfig::Inline { .. } => {}
            }
        }
        watch_paths.push(managed_dir.clone());

        let mut all_loaded: Vec<(ClipEntry, SnippetRecord)> = Vec::new();
        for config in configs {
            all_loaded.extend(Self::load_config_snippets(config).await);
        }
        all_loaded.extend(
            Self::load_directory_snippets(&managed_dir, SnippetSourceKind::ManagedFile, true).await,
        );
        for (clip, record) in &all_loaded {
            if let Some(path) = &record.path {
                let _ = file_path_to_id.insert(path.clone(), clip.id());
            }
        }

        let (event_handler, event_sender) = EventHandler::new(file_path_to_id);
        let mut watcher =
            notify::recommended_watcher(event_handler).context(error::CreateFileWatcherSnafu)?;
        for path in &watch_paths {
            if let Err(err) = watcher.watch(path, RecursiveMode::Recursive) {
                tracing::warn!("Could not watch snippet path {}, error: {err}", path.display());
            }
        }

        let mut records_map = HashMap::new();
        for (clip, record) in all_loaded {
            drop(records_map.insert(clip.id(), record));
        }

        Ok(Self {
            configs: configs.to_vec(),
            managed_dir,
            records: RwLock::new(records_map),
            event_sender,
            _watcher: watcher,
        })
    }

    pub(super) async fn initial_clips(&self) -> Vec<ClipEntry> {
        let mut clips = Vec::new();
        for config in &self.configs {
            for (clip, _) in Self::load_config_snippets(config).await {
                clips.push(clip);
            }
        }
        for (clip, _) in
            Self::load_directory_snippets(&self.managed_dir, SnippetSourceKind::ManagedFile, true)
                .await
        {
            clips.push(clip);
        }
        clips
    }

    pub(super) async fn record(&self, id: u64) -> Option<SnippetRecord> {
        self.records.read().await.get(&id).cloned()
    }

    pub(super) async fn add_managed_snippet(
        &self,
        name: Option<String>,
        content: &[u8],
        mime: &mime::Mime,
    ) -> Result<(ClipEntry, SnippetRecord), Error> {
        if content.is_empty() {
            return Err(Error::EmptySnippetContent);
        }
        if mime.type_() != mime::TEXT {
            return Err(Error::UnsupportedSnippetMime { mime: mime.to_string() });
        }
        if let Err(err) = simdutf8::basic::from_utf8(content) {
            return Err(Error::InvalidSnippetUtf8 { source: err });
        }

        let file_name = Self::sanitize_snippet_filename(name.as_deref(), content);
        let path = Self::unique_path(&self.managed_dir, &file_name);

        let mut file = tokio::fs::File::create(&path)
            .await
            .with_context(|_| error::WriteSnippetFileSnafu { path: path.clone() })?;
        file.write_all(content)
            .await
            .with_context(|_| error::WriteSnippetFileSnafu { path: path.clone() })?;
        file.flush().await.with_context(|_| error::WriteSnippetFileSnafu { path: path.clone() })?;

        let clip = ClipEntry::new(
            content,
            mime,
            clipcat_base::ClipboardKind::Clipboard,
            Some(OffsetDateTime::now_utc()),
        )
        .map_err(|_| Error::InvalidSnippetContent)?;

        let record = SnippetRecord {
            name: name.unwrap_or_else(|| file_name.clone()),
            path: Some(path),
            writable: true,
            source_kind: SnippetSourceKind::ManagedFile,
        };
        drop(self.records.write().await.insert(clip.id(), record.clone()));
        Ok((clip, record))
    }

    pub(super) async fn remove_snippet(&self, id: u64) -> Result<bool, Error> {
        let record = { self.records.read().await.get(&id).cloned() };
        let Some(record) = record else { return Ok(false) };

        if !record.writable || record.source_kind != SnippetSourceKind::ManagedFile {
            return Err(Error::SnippetNotRemovable { name: record.name });
        }

        if let Some(path) = &record.path {
            match tokio::fs::remove_file(path).await {
                Ok(()) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    return Err(Error::RemoveSnippetFile { path: path.clone(), source: err });
                }
            }
        }

        drop(self.records.write().await.remove(&id));
        Ok(true)
    }

    pub(super) fn subscribe(&self) -> super::SnippetWatcherEventReceiver {
        EventHandler::subscribe(&self.event_sender)
    }

    fn sanitize_snippet_filename(name: Option<&str>, content: &[u8]) -> String {
        let base = name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                s.chars()
                    .map(|c| {
                        if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect::<String>()
            })
            .filter(|s| !s.is_empty() && s != "." && s != "..");

        base.map_or_else(
            || {
                let ts = OffsetDateTime::now_utc().unix_timestamp();
                let mut hash: u32 = 0;
                for b in content.iter().take(256) {
                    hash = hash.wrapping_mul(31).wrapping_add(u32::from(*b));
                }
                format!("snippet-{ts}-{hash:08x}.txt")
            },
            |base| if base.contains('.') { base } else { format!("{base}.txt") },
        )
    }

    fn unique_path(dir: &Path, file_name: &str) -> PathBuf {
        let candidate = dir.join(file_name);
        if !candidate.exists() {
            return candidate;
        }
        let stem = Path::new(file_name).file_stem().and_then(|s| s.to_str()).unwrap_or("snippet");
        let ext = Path::new(file_name).extension().and_then(|s| s.to_str());
        for i in 1..1000_u32 {
            let name = ext.map_or_else(|| format!("{stem}-{i}"), |ext| format!("{stem}-{i}.{ext}"));
            let p = dir.join(name);
            if !p.exists() {
                return p;
            }
        }
        let now = OffsetDateTime::now_utc().unix_timestamp_nanos();
        dir.join(format!("{stem}-{now:x}"))
    }

    async fn load_config_snippets(
        config: &config::SnippetConfig,
    ) -> Vec<(ClipEntry, SnippetRecord)> {
        match config {
            config::SnippetConfig::Inline { name, content } => {
                let data = content.as_bytes().to_vec();
                if data.is_empty() || simdutf8::basic::from_utf8(&data).is_err() {
                    tracing::warn!("Snippet `{name}` is empty or invalid UTF-8, ignored");
                    return Vec::new();
                }
                ClipEntry::new(
                    &data,
                    &mime::TEXT_PLAIN_UTF_8,
                    clipcat_base::ClipboardKind::Clipboard,
                    Some(OffsetDateTime::UNIX_EPOCH),
                )
                .map_or_else(
                    |_| Vec::new(),
                    |clip| {
                        vec![(
                            clip,
                            SnippetRecord {
                                name: name.clone(),
                                path: None,
                                writable: false,
                                source_kind: SnippetSourceKind::InlineConfig,
                            },
                        )]
                    },
                )
            }
            config::SnippetConfig::File { name, path } => {
                Self::load_file_snippet(path, name, SnippetSourceKind::ConfigFile)
                    .await
                    .into_iter()
                    .collect()
            }
            config::SnippetConfig::Directory { name: _, path } => {
                Self::load_directory_snippets(path, SnippetSourceKind::ConfigDirectory, false).await
            }
        }
    }

    async fn load_file_snippet(
        path: &Path,
        name: &str,
        source_kind: SnippetSourceKind,
    ) -> Option<(ClipEntry, SnippetRecord)> {
        let data = match tokio::fs::read(path).await {
            Ok(d) => d,
            Err(err) => {
                tracing::warn!(
                    "Failed to load snippet `{name}` from `{}`, error: {err}",
                    path.display()
                );
                return None;
            }
        };
        if data.is_empty() || simdutf8::basic::from_utf8(&data).is_err() {
            return None;
        }
        let clip = ClipEntry::new(
            &data,
            &mime::TEXT_PLAIN_UTF_8,
            clipcat_base::ClipboardKind::Clipboard,
            Some(OffsetDateTime::UNIX_EPOCH),
        )
        .ok()?;
        let writable = Self::is_path_writable(path);
        Some((
            clip,
            SnippetRecord {
                name: name.to_owned(),
                path: Some(path.to_path_buf()),
                writable,
                source_kind,
            },
        ))
    }

    async fn load_directory_snippets(
        dir: &Path,
        source_kind: SnippetSourceKind,
        writable: bool,
    ) -> Vec<(ClipEntry, SnippetRecord)> {
        let mut out = Vec::new();
        let files = clipcat_base::utils::fs::read_dir_recursively_async(dir).await;
        for file in files {
            let Ok(data) = tokio::fs::read(&file).await else { continue };
            if data.is_empty() || simdutf8::basic::from_utf8(&data).is_err() {
                continue;
            }
            let Ok(clip) = ClipEntry::new(
                &data,
                &mime::TEXT_PLAIN_UTF_8,
                clipcat_base::ClipboardKind::Clipboard,
                Some(OffsetDateTime::UNIX_EPOCH),
            ) else {
                continue;
            };
            let name = file.file_name().and_then(|s| s.to_str()).unwrap_or("snippet").to_owned();
            let file_writable = writable && Self::is_path_writable(&file);
            out.push((
                clip,
                SnippetRecord { name, path: Some(file), writable: file_writable, source_kind },
            ));
        }
        out
    }

    fn is_path_writable(path: &Path) -> bool {
        std::fs::metadata(path).is_ok_and(|m| !m.permissions().readonly())
    }
}
