use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use clipcat_base::{ClipEntry, ClipSnippetMeta, SnippetSourceKind};
use notify::{Event, EventKind, event};
use time::OffsetDateTime;
use tokio::sync::broadcast;

#[derive(Clone, Debug)]
pub enum SnippetWatcherEvent {
    Add { clip: Box<ClipEntry>, meta: ClipSnippetMeta },
    Remove(u64),
}

pub struct SnippetWatcherEventReceiver {
    event_receiver: broadcast::Receiver<SnippetWatcherEvent>,
}

impl SnippetWatcherEventReceiver {
    pub async fn recv(&mut self) -> Option<SnippetWatcherEvent> {
        loop {
            match self.event_receiver.recv().await {
                Ok(event) => return Some(event),
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }
}

pub struct EventHandler {
    file_path_to_id: Arc<Mutex<HashMap<PathBuf, u64>>>,
    managed_dir: PathBuf,
    event_sender: broadcast::Sender<SnippetWatcherEvent>,
}

impl EventHandler {
    pub fn new(
        file_path_to_id: Arc<Mutex<HashMap<PathBuf, u64>>>,
        managed_dir: PathBuf,
    ) -> (Self, broadcast::Sender<SnippetWatcherEvent>) {
        let (event_sender, _event_receiver) = broadcast::channel(64);
        let sender = event_sender.clone();
        (Self { file_path_to_id, managed_dir, event_sender }, sender)
    }

    #[must_use]
    pub fn subscribe(
        event_sender: &broadcast::Sender<SnippetWatcherEvent>,
    ) -> SnippetWatcherEventReceiver {
        SnippetWatcherEventReceiver { event_receiver: event_sender.subscribe() }
    }

    pub fn on_snippet_modified(&self, paths: Vec<PathBuf>) {
        for file_path in paths {
            tracing::info!("Snippet `{}` is modified", file_path.display());
            // insert new snippet to clipboard manager
            if let Some((clip, meta)) = load(&file_path, &self.managed_dir) {
                let id = clip.id();
                let old_id = {
                    let mut map = self
                        .file_path_to_id
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    map.insert(file_path, id)
                };
                if let Some(old_id) = old_id {
                    if old_id == id {
                        continue;
                    }
                    // remove old snippet from clipboard manager
                    tracing::info!("Remove clip {old_id}");
                    drop(self.event_sender.send(SnippetWatcherEvent::Remove(old_id)));
                }
                drop(
                    self.event_sender.send(SnippetWatcherEvent::Add { clip: Box::new(clip), meta }),
                );
            }
        }
    }

    pub fn on_snippet_removed(&self, paths: Vec<PathBuf>) {
        for file_path in paths {
            tracing::info!("Snippet `{}` is removed", file_path.display());
            let id = {
                let mut map =
                    self.file_path_to_id.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                map.remove(&file_path)
            };
            if let Some(id) = id {
                // remove snippet from clipboard manager
                tracing::info!("Remove clip {id}");
                drop(self.event_sender.send(SnippetWatcherEvent::Remove(id)));
            }
        }
    }
}

impl notify::EventHandler for EventHandler {
    fn handle_event(&mut self, event: notify::Result<Event>) {
        match event {
            Ok(event) => match event.kind {
                EventKind::Create(event::CreateKind::File)
                | EventKind::Modify(event::ModifyKind::Data(_) | event::ModifyKind::Name(_)) => {
                    self.on_snippet_modified(event.paths);
                }
                EventKind::Remove(event::RemoveKind::File | event::RemoveKind::Any) => {
                    self.on_snippet_removed(event.paths);
                }
                _ => {}
            },
            Err(err) => tracing::warn!("Error occurs while watching file system, error: {err:?}"),
        }
    }
}

fn load<P>(path: P, managed_dir: &Path) -> Option<(ClipEntry, ClipSnippetMeta)>
where
    P: AsRef<Path>,
{
    let path = path.as_ref().to_path_buf();
    if path.file_name().and_then(|s| s.to_str()) == Some(".snippet-image-cache.json") {
        return None;
    }
    let data = match std::fs::read(&path) {
        Ok(data) => data,
        Err(err) => {
            tracing::warn!("Failed to load snippet from `{}`, error: {err}", path.display());
            return None;
        }
    };

    if data.is_empty() {
        tracing::warn!("Contents of `{}` is empty", path.display());
        return None;
    }

    let mime = infer_file_mime(&path, &data)?;
    let clip = ClipEntry::new_deferred(
        &data,
        &mime,
        clipcat_base::ClipboardKind::Clipboard,
        Some(OffsetDateTime::now_utc()),
    )
    .ok()?;

    let source_kind = if path.starts_with(managed_dir) {
        SnippetSourceKind::ManagedFile
    } else {
        SnippetSourceKind::File
    };
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("snippet").to_owned();
    let writable = std::fs::metadata(&path).is_ok_and(|m| !m.permissions().readonly());

    Some((clip, ClipSnippetMeta { name, path: Some(path), writable, source_kind }))
}

fn infer_file_mime(path: &Path, data: &[u8]) -> Option<mime::Mime> {
    if simdutf8::basic::from_utf8(data).is_ok() {
        return Some(mime::TEXT_PLAIN_UTF_8);
    }

    let ext = path.extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
    let mime = match ext.as_str() {
        "png" => mime::IMAGE_PNG,
        "jpg" | "jpeg" => mime::IMAGE_JPEG,
        "gif" => mime::IMAGE_GIF,
        "bmp" => mime::IMAGE_BMP,
        _ => return None,
    };

    let _clip = ClipEntry::new(
        data,
        &mime,
        clipcat_base::ClipboardKind::Clipboard,
        Some(OffsetDateTime::UNIX_EPOCH),
    )
    .ok()?;
    Some(mime)
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        io::Write,
        sync::{Arc, Mutex},
    };

    use super::{EventHandler, SnippetWatcherEvent, load};

    #[test]
    fn load_returns_none_for_missing_empty_and_invalid_utf8_files() {
        let dir = tempfile::tempdir().unwrap();

        let missing = dir.path().join("missing.txt");
        assert!(load(&missing, dir.path()).is_none());

        let empty = dir.path().join("empty.txt");
        drop(std::fs::File::create(&empty).unwrap());
        assert!(load(&empty, dir.path()).is_none());

        let invalid = dir.path().join("invalid.bin");
        let mut file = std::fs::File::create(&invalid).unwrap();
        file.write_all(&[0xff, 0xfe, 0xfd]).unwrap();
        assert!(load(&invalid, dir.path()).is_none());
    }

    #[test]
    fn load_returns_clip_for_valid_utf8_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snippet.txt");
        std::fs::write(&path, "hello snippet").unwrap();

        let (clip, meta) = load(&path, dir.path()).unwrap();
        assert_eq!(clip.as_utf8_string(), "hello snippet");
        assert_eq!(clip.mime().essence_str(), "text/plain");
        assert_eq!(meta.name, "snippet.txt");
    }

    #[test]
    fn load_returns_clip_for_supported_image_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snippet.png");
        let png = clipcat_base::encode_raw_rgba_as_png(1, 1, &[255, 0, 0, 255]).unwrap();
        std::fs::write(&path, png).unwrap();

        let (clip, meta) = load(&path, dir.path()).unwrap();
        assert_eq!(clip.mime(), mime::IMAGE_PNG);
        assert_eq!(meta.name, "snippet.png");
    }

    #[tokio::test]
    async fn on_snippet_modified_emits_add_event() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snippet.txt");
        std::fs::write(&path, "first").unwrap();

        let (handler, sender) =
            EventHandler::new(Arc::new(Mutex::new(HashMap::new())), dir.path().to_path_buf());
        let mut receiver = EventHandler::subscribe(&sender);
        handler.on_snippet_modified(vec![path]);

        match receiver.recv().await {
            Some(SnippetWatcherEvent::Add { clip, .. }) => {
                assert_eq!(clip.as_utf8_string(), "first");
            }
            Some(SnippetWatcherEvent::Remove(_)) => panic!("expected add event"),
            None => panic!("expected event"),
        }
    }

    #[tokio::test]
    async fn on_snippet_modified_replaces_existing_id() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snippet.txt");
        std::fs::write(&path, "first").unwrap();
        let (old_clip, _) = load(&path, dir.path()).unwrap();

        let mut map = HashMap::new();
        let _unused = map.insert(path.clone(), old_clip.id());
        let (handler, sender) =
            EventHandler::new(Arc::new(Mutex::new(map)), dir.path().to_path_buf());
        let mut receiver = EventHandler::subscribe(&sender);

        std::fs::write(&path, "second").unwrap();
        handler.on_snippet_modified(vec![path.clone()]);

        match receiver.recv().await {
            Some(SnippetWatcherEvent::Remove(id)) => assert_eq!(id, old_clip.id()),
            Some(SnippetWatcherEvent::Add { .. }) => panic!("expected remove event first"),
            None => panic!("expected remove event"),
        }
        match receiver.recv().await {
            Some(SnippetWatcherEvent::Add { clip, .. }) => {
                assert_eq!(clip.as_utf8_string(), "second");
                assert_ne!(clip.id(), old_clip.id());
            }
            Some(SnippetWatcherEvent::Remove(_)) | None => panic!("expected add event"),
        }
    }

    #[tokio::test]
    async fn on_snippet_removed_emits_remove_event_for_known_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snippet.txt");
        std::fs::write(&path, "first").unwrap();
        let (clip, _) = load(&path, dir.path()).unwrap();

        let mut map = HashMap::new();
        let _unused = map.insert(path.clone(), clip.id());
        let (handler, sender) =
            EventHandler::new(Arc::new(Mutex::new(map)), dir.path().to_path_buf());
        let mut receiver = EventHandler::subscribe(&sender);

        handler.on_snippet_removed(vec![path]);

        match receiver.recv().await {
            Some(SnippetWatcherEvent::Remove(id)) => assert_eq!(id, clip.id()),
            Some(SnippetWatcherEvent::Add { .. }) => panic!("expected remove event"),
            None => panic!("expected event"),
        }
    }

    #[test]
    fn on_snippet_removed_ignores_unknown_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unknown.txt");
        let (handler, sender) =
            EventHandler::new(Arc::new(Mutex::new(HashMap::new())), dir.path().to_path_buf());
        let mut receiver = EventHandler::subscribe(&sender);
        handler.on_snippet_removed(vec![path]);
        assert!(receiver.event_receiver.try_recv().is_err());
    }
}
