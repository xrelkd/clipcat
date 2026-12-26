use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex as StdMutex},
};

use clipcat_base::{ClipEntry, ClipSnippetMeta, SnippetSourceKind};
use notify::{RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use snafu::ResultExt;
use time::OffsetDateTime;
use tokio::{
    io::AsyncWriteExt,
    sync::{RwLock, broadcast},
};

use crate::{
    config, error,
    error::Error,
    snippets::{
        LoadedSnippet, SnippetWatcherEvent, SnippetWatcherEventReceiver,
        event_handler::EventHandler,
    },
};

const IMAGE_META_CACHE_VERSION: u32 = 2;

pub(super) struct SnippetManagerInner {
    managed_dir: PathBuf,
    records: RwLock<HashMap<u64, ClipSnippetMeta>>,
    file_path_to_id: Arc<StdMutex<HashMap<PathBuf, u64>>>,
    event_sender: broadcast::Sender<SnippetWatcherEvent>,
    initial_clips: Vec<LoadedSnippet>,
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

        let file_path_to_id = Arc::new(StdMutex::new(HashMap::new()));
        let mut watch_paths = configs
            .iter()
            .filter_map(|config| match config {
                config::SnippetConfig::File { path, .. }
                | config::SnippetConfig::Directory { path, .. } => Some(path.clone()),
                config::SnippetConfig::Inline { .. } => None,
            })
            .collect::<Vec<PathBuf>>();
        watch_paths.push(managed_dir.clone());

        let mut image_cache = Self::load_image_cache(&managed_dir).await;
        let mut all_loaded: Vec<LoadedSnippet> = Vec::new();
        for config in configs {
            all_loaded.extend(Self::load_config_snippets(config, &mut image_cache).await);
        }
        all_loaded.extend(
            Self::load_directory_snippets(
                &managed_dir,
                SnippetSourceKind::ManagedFile,
                true,
                &mut image_cache,
            )
            .await,
        );
        image_cache.retain(|path, _| Path::new(path).exists());
        Self::save_image_cache(&managed_dir, &image_cache).await;
        for item in &all_loaded {
            if let Some(path) = &item.meta.path {
                let mut map =
                    file_path_to_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let _ = map.insert(path.clone(), item.entry.id());
            }
        }

        let (event_handler, event_sender) =
            EventHandler::new(file_path_to_id.clone(), managed_dir.clone());
        let mut watcher =
            notify::recommended_watcher(event_handler).context(error::CreateFileWatcherSnafu)?;
        for path in &watch_paths {
            if let Err(err) = watcher.watch(path, RecursiveMode::Recursive) {
                tracing::warn!("Could not watch snippet path {}, error: {err}", path.display());
            }
        }

        let mut records_map = HashMap::new();
        for item in &all_loaded {
            drop(records_map.insert(item.entry.id(), item.meta.clone()));
        }

        Ok(Self {
            managed_dir,
            records: RwLock::new(records_map),
            file_path_to_id,
            event_sender,
            initial_clips: all_loaded,
            _watcher: watcher,
        })
    }

    pub(super) fn initial_clips(&self) -> Vec<LoadedSnippet> { self.initial_clips.clone() }

    pub(super) async fn add_managed_snippet(
        &self,
        name: Option<String>,
        content: &[u8],
        mime: &mime::Mime,
    ) -> Result<LoadedSnippet, Error> {
        if content.is_empty() {
            return Err(Error::EmptySnippetContent);
        }

        let normalized_mime = Self::normalize_supported_mime(mime, content)?;
        let file_name = Self::sanitize_snippet_filename(name.as_deref(), content, &normalized_mime);
        let path = Self::unique_path(&self.managed_dir, &file_name);

        let mut file = tokio::fs::File::create(&path)
            .await
            .with_context(|_| error::WriteSnippetFileSnafu { path: path.clone() })?;
        file.write_all(content)
            .await
            .with_context(|_| error::WriteSnippetFileSnafu { path: path.clone() })?;
        file.flush().await.with_context(|_| error::WriteSnippetFileSnafu { path: path.clone() })?;

        let clip = ClipEntry::new_deferred(
            content,
            &normalized_mime,
            clipcat_base::ClipboardKind::Clipboard,
            Some(OffsetDateTime::now_utc()),
        )
        .map_err(|_| Error::InvalidSnippetContent)?;

        if normalized_mime.type_() == mime::IMAGE {
            let mut image_cache = Self::load_image_cache(&self.managed_dir).await;
            if let Some(fingerprint) = Self::file_fingerprint(&path).await {
                let key = Self::cache_key(&path);
                drop(
                    image_cache
                        .insert(key, Self::make_cache_entry(&clip, fingerprint, &normalized_mime)),
                );
            }
            Self::save_image_cache(&self.managed_dir, &image_cache).await;
        }

        let record = ClipSnippetMeta {
            name: name.unwrap_or_else(|| file_name.clone()),
            path: Some(path.clone()),
            writable: true,
            source_kind: SnippetSourceKind::ManagedFile,
        };
        {
            let mut map =
                self.file_path_to_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let _ = map.insert(path, clip.id());
        }
        drop(self.records.write().await.insert(clip.id(), record.clone()));
        Ok(LoadedSnippet { entry: clip, meta: record })
    }

    pub(super) async fn update_snippet(
        &self,
        id: u64,
        content: &[u8],
        mime: &mime::Mime,
    ) -> Result<LoadedSnippet, Error> {
        if content.is_empty() {
            return Err(Error::EmptySnippetContent);
        }
        if mime.type_() != mime::TEXT {
            return Err(Error::SnippetImageEditUnsupported);
        }
        let normalized_mime = Self::normalize_supported_mime(mime, content)?;

        let record = { self.records.read().await.get(&id).cloned() };
        let Some(record) = record else {
            return Err(Error::ClipNotFound { id });
        };
        if !record.writable {
            return Err(Error::SnippetNotEditable { name: record.name });
        }

        if let Some(path) = &record.path {
            let mut file = tokio::fs::File::create(path)
                .await
                .with_context(|_| error::WriteSnippetFileSnafu { path: path.clone() })?;
            file.write_all(content)
                .await
                .with_context(|_| error::WriteSnippetFileSnafu { path: path.clone() })?;
            file.flush()
                .await
                .with_context(|_| error::WriteSnippetFileSnafu { path: path.clone() })?;
        }

        let clip = ClipEntry::new_deferred(
            content,
            &normalized_mime,
            clipcat_base::ClipboardKind::Clipboard,
            Some(OffsetDateTime::now_utc()),
        )
        .map_err(|_| Error::InvalidSnippetContent)?;

        if let Some(path) = &record.path {
            let mut map =
                self.file_path_to_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let _ = map.insert(path.clone(), clip.id());
        }
        {
            let mut records = self.records.write().await;
            drop(records.remove(&id));
            drop(records.insert(clip.id(), record.clone()));
        }

        Ok(LoadedSnippet { entry: clip, meta: record })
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

        if let Some(path) = &record.path {
            let mut map =
                self.file_path_to_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let _ = map.remove(path);
        }
        drop(self.records.write().await.remove(&id));
        Ok(true)
    }

    pub(super) async fn forget_snippet(&self, id: u64) -> bool {
        let removed = self.records.write().await.remove(&id);
        if let Some(record) = &removed
            && let Some(path) = &record.path
        {
            let mut map =
                self.file_path_to_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if map.get(path).copied() == Some(id) {
                let _ = map.remove(path);
            }
        }
        removed.is_some()
    }

    pub(super) async fn upsert_loaded_snippet(&self, snippet: &LoadedSnippet) -> Option<u64> {
        let new_id = snippet.entry.id();
        let previous_id = snippet.meta.path.as_ref().and_then(|path| {
            let mut map =
                self.file_path_to_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            map.insert(path.clone(), new_id).filter(|old| *old != new_id)
        });
        let mut records = self.records.write().await;
        if let Some(old_id) = previous_id {
            drop(records.remove(&old_id));
        }
        drop(records.insert(new_id, snippet.meta.clone()));
        previous_id
    }

    pub(super) fn subscribe(&self) -> SnippetWatcherEventReceiver {
        EventHandler::subscribe(&self.event_sender)
    }

    fn normalize_supported_mime(mime: &mime::Mime, content: &[u8]) -> Result<mime::Mime, Error> {
        if mime.type_() == mime::TEXT {
            if let Err(source) = simdutf8::basic::from_utf8(content) {
                return Err(Error::InvalidSnippetUtf8 { source });
            }
            return Ok(mime::TEXT_PLAIN_UTF_8);
        }

        if mime.type_() == mime::IMAGE {
            let normalized = Self::supported_image_mime(mime)
                .ok_or_else(|| Error::UnsupportedSnippetMime { mime: mime.to_string() })?;
            // Validate image payload by constructing an entry.
            drop(
                ClipEntry::new(
                    content,
                    &normalized,
                    clipcat_base::ClipboardKind::Clipboard,
                    Some(OffsetDateTime::UNIX_EPOCH),
                )
                .map_err(|_| Error::InvalidSnippetContent)?,
            );
            return Ok(normalized);
        }

        Err(Error::UnsupportedSnippetMime { mime: mime.to_string() })
    }

    fn supported_image_mime(mime: &mime::Mime) -> Option<mime::Mime> {
        match mime.subtype() {
            mime::PNG => Some(mime::IMAGE_PNG),
            mime::JPEG => Some(mime::IMAGE_JPEG),
            mime::GIF => Some(mime::IMAGE_GIF),
            mime::BMP => Some(mime::IMAGE_BMP),
            _ => None,
        }
    }

    fn extension_for_mime(mime: &mime::Mime) -> &'static str {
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

    fn sanitize_snippet_filename(name: Option<&str>, content: &[u8], mime: &mime::Mime) -> String {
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

        let ext = Self::extension_for_mime(mime);
        base.map_or_else(
            || {
                let ts = OffsetDateTime::now_utc().unix_timestamp();
                let mut hash: u32 = 0;
                for b in content.iter().take(256) {
                    hash = hash.wrapping_mul(31).wrapping_add(u32::from(*b));
                }
                format!("snippet-{ts}-{hash:08x}.{ext}")
            },
            |base| {
                if Path::new(&base).extension().is_some() { base } else { format!("{base}.{ext}") }
            },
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

    fn image_cache_path(managed_dir: &Path) -> PathBuf {
        managed_dir.join(".snippet-image-cache.json")
    }

    async fn load_image_cache(managed_dir: &Path) -> HashMap<String, CachedImageMeta> {
        let path = Self::image_cache_path(managed_dir);
        let Ok(data) = tokio::fs::read(path).await else {
            return HashMap::new();
        };
        let parsed = serde_json::from_slice::<ImageMetaCacheFile>(&data).unwrap_or_default();
        if parsed.version == IMAGE_META_CACHE_VERSION { parsed.entries } else { HashMap::new() }
    }

    async fn save_image_cache(managed_dir: &Path, cache: &HashMap<String, CachedImageMeta>) {
        let path = Self::image_cache_path(managed_dir);
        let payload =
            ImageMetaCacheFile { version: IMAGE_META_CACHE_VERSION, entries: cache.clone() };
        if let Ok(data) = serde_json::to_vec(&payload) {
            drop(tokio::fs::write(path, data).await);
        }
    }

    async fn file_fingerprint(path: &Path) -> Option<FileFingerprint> {
        let metadata = tokio::fs::metadata(path).await.ok()?;
        let modified = metadata.modified().ok()?;
        let duration = modified.duration_since(std::time::UNIX_EPOCH).ok()?;
        let (inode, ctime_secs, ctime_nanos) = Self::metadata_identity(&metadata);
        Some(FileFingerprint {
            mtime_secs: i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
            mtime_nanos: duration.subsec_nanos(),
            len: metadata.len(),
            inode,
            ctime_secs,
            ctime_nanos,
        })
    }

    #[cfg(unix)]
    fn metadata_identity(metadata: &std::fs::Metadata) -> (Option<u64>, Option<i64>, Option<u32>) {
        use std::os::unix::fs::MetadataExt;
        let ctime = metadata.ctime();
        let ctime_nsec = metadata.ctime_nsec();
        let (ctime_secs, ctime_nanos) = if ctime >= 0 && ctime_nsec >= 0 {
            (Some(ctime), Some(u32::try_from(ctime_nsec).unwrap_or_default()))
        } else {
            (None, None)
        };
        (Some(metadata.ino()), ctime_secs, ctime_nanos)
    }

    #[cfg(not(unix))]
    fn metadata_identity(_metadata: &std::fs::Metadata) -> (Option<u64>, Option<i64>, Option<u32>) {
        (None, None, None)
    }

    fn fingerprint_matches(cached: &CachedImageMeta, fingerprint: FileFingerprint) -> bool {
        cached.mtime_secs == fingerprint.mtime_secs
            && cached.mtime_nanos == fingerprint.mtime_nanos
            && cached.len == fingerprint.len
            && cached.inode == fingerprint.inode
            && cached.ctime_secs == fingerprint.ctime_secs
            && cached.ctime_nanos == fingerprint.ctime_nanos
    }

    fn build_cached_image_entry(
        path: &Path,
        name: &str,
        mime: &mime::Mime,
        cached: &CachedImageMeta,
        source_kind: SnippetSourceKind,
        writable: bool,
    ) -> LoadedSnippet {
        let clip = ClipEntry::deferred_image(clipcat_base::DeferredImageMeta {
            width: cached.width,
            height: cached.height,
            byte_length: cached.byte_length,
            mime: mime.clone(),
            sha256_digest: cached.digest.clone(),
            clipboard_kind: clipcat_base::ClipboardKind::Clipboard,
            timestamp: Some(OffsetDateTime::UNIX_EPOCH),
        });
        LoadedSnippet {
            entry: clip,
            meta: ClipSnippetMeta {
                name: name.to_owned(),
                path: Some(path.to_path_buf()),
                writable,
                source_kind,
            },
        }
    }

    fn cache_key(path: &Path) -> String { path.to_string_lossy().into_owned() }

    fn make_cache_entry(
        clip: &ClipEntry,
        fingerprint: FileFingerprint,
        mime: &mime::Mime,
    ) -> CachedImageMeta {
        let (width, height) = clip.image_dimensions().unwrap_or((0, 0));
        CachedImageMeta {
            mtime_secs: fingerprint.mtime_secs,
            mtime_nanos: fingerprint.mtime_nanos,
            len: fingerprint.len,
            inode: fingerprint.inode,
            ctime_secs: fingerprint.ctime_secs,
            ctime_nanos: fingerprint.ctime_nanos,
            digest: clip.sha256_digest().to_vec(),
            width,
            height,
            byte_length: clip.len(),
            mime_essence: mime.essence_str().to_owned(),
        }
    }

    async fn load_config_snippets(
        config: &config::SnippetConfig,
        image_cache: &mut HashMap<String, CachedImageMeta>,
    ) -> Vec<LoadedSnippet> {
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
                        vec![LoadedSnippet {
                            entry: clip,
                            meta: ClipSnippetMeta {
                                name: name.clone(),
                                path: None,
                                writable: false,
                                source_kind: SnippetSourceKind::Inline,
                            },
                        }]
                    },
                )
            }
            config::SnippetConfig::File { name, path } => {
                Self::load_file_snippet(path, name, SnippetSourceKind::File, image_cache)
                    .await
                    .into_iter()
                    .collect()
            }
            config::SnippetConfig::Directory { name: _, path } => {
                Self::load_directory_snippets(
                    path,
                    SnippetSourceKind::Directory,
                    false,
                    image_cache,
                )
                .await
            }
        }
    }

    async fn load_file_snippet(
        path: &Path,
        name: &str,
        source_kind: SnippetSourceKind,
        image_cache: &mut HashMap<String, CachedImageMeta>,
    ) -> Option<LoadedSnippet> {
        let writable = Self::is_path_writable(path).await;

        // Fast path for unchanged image snippets: reuse cached digest/metadata.
        if let Some(fingerprint) = Self::file_fingerprint(path).await {
            let key = Self::cache_key(path);
            if let Some(cached) = image_cache.get(&key)
                && Self::fingerprint_matches(cached, fingerprint)
                && let Ok(mime) = cached.mime_essence.parse::<mime::Mime>()
                && mime.type_() == mime::IMAGE
            {
                return Some(Self::build_cached_image_entry(
                    path,
                    name,
                    &mime,
                    cached,
                    source_kind,
                    writable,
                ));
            }
        }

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
        if data.is_empty() {
            return None;
        }

        let mime = Self::infer_file_mime(path, &data)?;
        let clip = ClipEntry::new_deferred(
            &data,
            &mime,
            clipcat_base::ClipboardKind::Clipboard,
            Some(OffsetDateTime::UNIX_EPOCH),
        )
        .ok()?;

        if mime.type_() == mime::IMAGE
            && let Some(fingerprint) = Self::file_fingerprint(path).await
        {
            let key = Self::cache_key(path);
            drop(image_cache.insert(key, Self::make_cache_entry(&clip, fingerprint, &mime)));
        }

        Some(LoadedSnippet {
            entry: clip,
            meta: ClipSnippetMeta {
                name: name.to_owned(),
                path: Some(path.to_path_buf()),
                writable,
                source_kind,
            },
        })
    }

    async fn load_directory_snippets(
        dir: &Path,
        source_kind: SnippetSourceKind,
        writable: bool,
        image_cache: &mut HashMap<String, CachedImageMeta>,
    ) -> Vec<LoadedSnippet> {
        let mut out = Vec::new();
        let files = clipcat_base::utils::fs::read_dir_recursively_async(dir).await;
        for file in files {
            if file.file_name().and_then(|s| s.to_str()) == Some(".snippet-image-cache.json") {
                continue;
            }
            let file_writable = writable && Self::is_path_writable(&file).await;

            if let Some(fingerprint) = Self::file_fingerprint(&file).await {
                let key = Self::cache_key(&file);
                if let Some(cached) = image_cache.get(&key)
                    && Self::fingerprint_matches(cached, fingerprint)
                    && let Ok(mime) = cached.mime_essence.parse::<mime::Mime>()
                    && mime.type_() == mime::IMAGE
                {
                    let name =
                        file.file_name().and_then(|s| s.to_str()).unwrap_or("snippet").to_owned();
                    out.push(Self::build_cached_image_entry(
                        &file,
                        &name,
                        &mime,
                        cached,
                        source_kind,
                        file_writable,
                    ));
                    continue;
                }
            }

            let Ok(data) = tokio::fs::read(&file).await else { continue };
            if data.is_empty() {
                continue;
            }
            let Some(mime) = Self::infer_file_mime(&file, &data) else {
                continue;
            };
            let Ok(clip) = ClipEntry::new_deferred(
                &data,
                &mime,
                clipcat_base::ClipboardKind::Clipboard,
                Some(OffsetDateTime::UNIX_EPOCH),
            ) else {
                continue;
            };

            if mime.type_() == mime::IMAGE
                && let Some(fingerprint) = Self::file_fingerprint(&file).await
            {
                let key = Self::cache_key(&file);
                drop(image_cache.insert(key, Self::make_cache_entry(&clip, fingerprint, &mime)));
            }

            let name = file.file_name().and_then(|s| s.to_str()).unwrap_or("snippet").to_owned();
            out.push(LoadedSnippet {
                entry: clip,
                meta: ClipSnippetMeta {
                    name,
                    path: Some(file),
                    writable: file_writable,
                    source_kind,
                },
            });
        }
        out
    }

    fn infer_file_mime(path: &Path, data: &[u8]) -> Option<mime::Mime> {
        if simdutf8::basic::from_utf8(data).is_ok() {
            return Some(mime::TEXT_PLAIN_UTF_8);
        }

        let ext =
            path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
        let mime = match ext.as_str() {
            "png" => mime::IMAGE_PNG,
            "jpg" | "jpeg" => mime::IMAGE_JPEG,
            "gif" => mime::IMAGE_GIF,
            "bmp" => mime::IMAGE_BMP,
            _ => return None,
        };

        // Ensure it is a supported/parseable image payload.
        let _clip = ClipEntry::new(
            data,
            &mime,
            clipcat_base::ClipboardKind::Clipboard,
            Some(OffsetDateTime::UNIX_EPOCH),
        )
        .ok()?;
        Some(mime)
    }

    async fn is_path_writable(path: &Path) -> bool {
        tokio::fs::metadata(path).await.is_ok_and(|m| !m.permissions().readonly())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
struct CachedImageMeta {
    mtime_secs: i64,
    mtime_nanos: u32,
    len: u64,
    #[serde(default)]
    inode: Option<u64>,
    #[serde(default)]
    ctime_secs: Option<i64>,
    #[serde(default)]
    ctime_nanos: Option<u32>,
    digest: Vec<u8>,
    width: usize,
    height: usize,
    byte_length: usize,
    mime_essence: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct ImageMetaCacheFile {
    version: u32,
    entries: HashMap<String, CachedImageMeta>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FileFingerprint {
    mtime_secs: i64,
    mtime_nanos: u32,
    len: u64,
    inode: Option<u64>,
    ctime_secs: Option<i64>,
    ctime_nanos: Option<u32>,
}
