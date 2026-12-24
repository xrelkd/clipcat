use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use clipcat_base::ClipEntry;
use notify::{Event, EventKind, event};
use tokio::sync::broadcast;

#[derive(Clone, Debug)]
pub enum SnippetWatcherEvent {
    Add(ClipEntry),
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
    file_path_to_id: HashMap<PathBuf, u64>,
    event_sender: broadcast::Sender<SnippetWatcherEvent>,
}

impl EventHandler {
    pub fn new(
        file_path_to_id: HashMap<PathBuf, u64>,
    ) -> (Self, broadcast::Sender<SnippetWatcherEvent>) {
        let (event_sender, _event_receiver) = broadcast::channel(64);
        let sender = event_sender.clone();
        (Self { file_path_to_id, event_sender }, sender)
    }

    #[must_use]
    pub fn subscribe(
        event_sender: &broadcast::Sender<SnippetWatcherEvent>,
    ) -> SnippetWatcherEventReceiver {
        SnippetWatcherEventReceiver { event_receiver: event_sender.subscribe() }
    }

    pub fn on_snippet_modified(&mut self, paths: Vec<PathBuf>) {
        for file_path in paths {
            tracing::info!("Snippet `{}` is modified", file_path.display());
            // insert new snippet to clipboard manager
            if let Some(clip) = load(&file_path) {
                let id = clip.id();
                if let Some(id) = self.file_path_to_id.insert(file_path, id) {
                    // remove old snippet from clipboard manager
                    tracing::info!("Remove clip {id}");
                    drop(self.event_sender.send(SnippetWatcherEvent::Remove(id)));
                }
                drop(self.event_sender.send(SnippetWatcherEvent::Add(clip)));
            }
        }
    }

    pub fn on_snippet_removed(&mut self, paths: Vec<PathBuf>) {
        for file_path in paths {
            tracing::info!("Snippet `{}` is removed", file_path.display());
            if let Some(id) = self.file_path_to_id.remove(&file_path) {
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

fn load<P>(path: P) -> Option<ClipEntry>
where
    P: AsRef<Path>,
{
    let path = path.as_ref().to_path_buf();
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

    if let Err(err) = simdutf8::basic::from_utf8(&data) {
        tracing::warn!("Contents of `{}` is not valid UTF-8, error: {err}", path.display());
        return None;
    }

    ClipEntry::new(&data, &mime::TEXT_PLAIN_UTF_8, clipcat_base::ClipboardKind::Clipboard, None)
        .ok()
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, io::Write};

    use super::{EventHandler, SnippetWatcherEvent, load};

    #[test]
    fn load_returns_none_for_missing_empty_and_invalid_utf8_files() {
        let dir = tempfile::tempdir().unwrap();

        let missing = dir.path().join("missing.txt");
        assert!(load(&missing).is_none());

        let empty = dir.path().join("empty.txt");
        drop(std::fs::File::create(&empty).unwrap());
        assert!(load(&empty).is_none());

        let invalid = dir.path().join("invalid.bin");
        let mut file = std::fs::File::create(&invalid).unwrap();
        file.write_all(&[0xff, 0xfe, 0xfd]).unwrap();
        assert!(load(&invalid).is_none());
    }

    #[test]
    fn load_returns_clip_for_valid_utf8_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snippet.txt");
        std::fs::write(&path, "hello snippet").unwrap();

        let clip = load(&path).unwrap();
        assert_eq!(clip.as_utf8_string(), "hello snippet");
        assert_eq!(clip.mime().essence_str(), "text/plain");
    }

    #[tokio::test]
    async fn on_snippet_modified_emits_add_event() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snippet.txt");
        std::fs::write(&path, "first").unwrap();

        let (mut handler, sender) = EventHandler::new(HashMap::new());
        let mut receiver = EventHandler::subscribe(&sender);
        handler.on_snippet_modified(vec![path]);

        match receiver.recv().await {
            Some(SnippetWatcherEvent::Add(clip)) => {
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
        let old_clip = load(&path).unwrap();

        let mut map = HashMap::new();
        let _unused = map.insert(path.clone(), old_clip.id());
        let (mut handler, sender) = EventHandler::new(map);
        let mut receiver = EventHandler::subscribe(&sender);

        std::fs::write(&path, "second").unwrap();
        handler.on_snippet_modified(vec![path.clone()]);

        match receiver.recv().await {
            Some(SnippetWatcherEvent::Remove(id)) => assert_eq!(id, old_clip.id()),
            Some(SnippetWatcherEvent::Add(_)) => panic!("expected remove event first"),
            None => panic!("expected remove event"),
        }
        match receiver.recv().await {
            Some(SnippetWatcherEvent::Add(clip)) => {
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
        let clip = load(&path).unwrap();

        let mut map = HashMap::new();
        let _unused = map.insert(path.clone(), clip.id());
        let (mut handler, sender) = EventHandler::new(map);
        let mut receiver = EventHandler::subscribe(&sender);

        handler.on_snippet_removed(vec![path]);

        match receiver.recv().await {
            Some(SnippetWatcherEvent::Remove(id)) => assert_eq!(id, clip.id()),
            Some(SnippetWatcherEvent::Add(_)) => panic!("expected remove event"),
            None => panic!("expected event"),
        }
    }

    #[test]
    fn on_snippet_removed_ignores_unknown_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unknown.txt");
        let (mut handler, sender) = EventHandler::new(HashMap::new());
        let mut receiver = EventHandler::subscribe(&sender);
        handler.on_snippet_removed(vec![path]);
        assert!(receiver.event_receiver.try_recv().is_err());
    }
}
