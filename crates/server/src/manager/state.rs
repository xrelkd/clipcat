use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::Arc,
};

use clipcat_base::{ClipEntry, ClipEntryMetadata, ClipboardContent, ClipboardKind};
use time::OffsetDateTime;
use tokio::sync::broadcast;

use crate::{backend::ClipboardBackend, notification};

const CLIP_EVENT_CHANNEL_CAPACITY: usize = 64;

pub(super) struct ClipboardManagerState<Notification> {
    backend: Arc<dyn ClipboardBackend>,

    primary_threshold: time::Duration,

    capacity: usize,

    clips: HashMap<u64, ClipEntry>,

    current_clips: [Option<u64>; ClipboardKind::MAX_LENGTH],

    timestamp_to_id: BTreeMap<OffsetDateTime, u64>,

    snippet_ids: HashSet<u64>,

    notification: Notification,

    clip_sender: broadcast::Sender<ClipEntry>,
}

impl<Notification> ClipboardManagerState<Notification>
where
    Notification: notification::Notification,
{
    pub(super) fn new(
        backend: Arc<dyn ClipboardBackend>,
        capacity: usize,
        primary_threshold: time::Duration,
        notification: Notification,
    ) -> Self {
        let (clip_sender, _) = broadcast::channel(CLIP_EVENT_CHANNEL_CAPACITY);
        Self {
            backend,
            primary_threshold,
            capacity,
            clips: HashMap::new(),
            current_clips: [None; ClipboardKind::MAX_LENGTH],
            timestamp_to_id: BTreeMap::new(),
            snippet_ids: HashSet::new(),
            notification,
            clip_sender,
        }
    }

    pub(super) fn subscribe(&self) -> broadcast::Receiver<ClipEntry> {
        self.clip_sender.subscribe()
    }

    pub(super) const fn capacity(&self) -> usize { self.capacity }

    pub(super) fn backend(&self) -> Arc<dyn ClipboardBackend> { self.backend.clone() }

    pub(super) fn import(&mut self, clips: &[ClipEntry]) { self.import_iter(clips.iter()); }

    pub(super) fn import_iter<'a>(&mut self, clips_iter: impl Iterator<Item = &'a ClipEntry>) {
        self.clips.clear();
        self.timestamp_to_id.clear();
        for clip in clips_iter {
            let (id, timestamp) = (clip.id(), clip.timestamp());
            let _ = self.timestamp_to_id.insert(timestamp, id);
            drop(self.clips.insert(id, clip.clone()));
        }

        self.remove_oldest();
    }

    pub(super) fn insert_snippets(&mut self, snippets: &[ClipEntry]) {
        for clip in snippets {
            let (id, timestamp) = (clip.id(), clip.timestamp());
            let _ = self.timestamp_to_id.insert(timestamp, id);
            drop(self.clips.insert(id, clip.clone()));
            let _unused = self.snippet_ids.insert(id);
        }

        self.remove_oldest();
    }

    pub(super) fn export(&self, with_snippets: bool) -> Vec<ClipEntry> {
        self.iter()
            .filter(|entry| {
                let is_snippet = self.is_snippet(entry.id());
                !is_snippet || with_snippets
            })
            .cloned()
            .collect()
    }

    pub(super) fn list(&self, preview_length: usize) -> Vec<ClipEntryMetadata> {
        self.iter().map(|entry| entry.metadata(Some(preview_length))).collect()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &ClipEntry> { self.clips.values() }

    pub(super) fn get(&self, id: u64) -> Option<ClipEntry> { self.clips.get(&id).cloned() }

    pub(super) fn get_current_clip(&self, kind: ClipboardKind) -> Option<ClipEntry> {
        self.current_clips[usize::from(kind)].and_then(|id| self.clips.get(&id).cloned())
    }

    pub(super) fn insert(&mut self, data: ClipEntry) -> u64 { self.insert_inner(data) }

    fn insert_inner(&mut self, entry: ClipEntry) -> u64 {
        match entry.as_ref() {
            ClipboardContent::Image { width, height, bytes } => {
                self.notification.on_image_fetched(bytes.len(), *width, *height);
            }
            ClipboardContent::Plaintext(text) => {
                self.notification.on_plaintext_fetched(text.chars().count());

                if let Some(id) = self.current_clips[usize::from(entry.kind())]
                    && let Some(current_clip) = self.clips.get(&id)
                    && entry.timestamp() - current_clip.timestamp() < self.primary_threshold
                    && let ClipboardContent::Plaintext(current_text) = current_clip.as_ref()
                {
                    let text = text.as_bytes();
                    let current_text = current_text.as_bytes();
                    let len = text.len().min(current_text.len());
                    if text[..len] == current_text[..len]
                        && let Some(clip) = self.clips.remove(&id)
                    {
                        let _id = self.timestamp_to_id.remove(&clip.timestamp());
                    }
                }
            }
        }

        let (id, timestamp) = (entry.id(), entry.timestamp());
        self.current_clips[usize::from(entry.kind())] = Some(id);
        drop(self.clips.insert(id, entry.clone()));
        let _unused = self.timestamp_to_id.insert(timestamp, id);
        self.remove_oldest();
        let _unused = self.clip_sender.send(entry);
        id
    }

    pub(super) fn len(&self) -> usize { self.clips.len() }

    pub(super) fn is_empty(&self) -> bool { self.clips.is_empty() }

    fn remove_oldest(&mut self) {
        if self.is_empty() {
            return;
        }

        let snippet_count = self.snippet_ids.len();
        let now = OffsetDateTime::now_utc();

        while self.clips.len() > self.capacity + snippet_count {
            if let Some((timestamp, id)) = self.timestamp_to_id.pop_first() {
                if self.snippet_ids.contains(&id) {
                    tracing::trace!("Retain snippet clip and update its timestamp (id: {id})");
                    let _ = self.timestamp_to_id.insert(now, id);
                    let _ = self.clips.get_mut(&id).map(|entry| entry.set_timestamp(now));
                } else {
                    tracing::trace!("Remove old clip (id: {id}, timestamp: {timestamp})");
                    drop(self.clips.remove(&id));
                }
            }
        }
    }

    pub(super) fn remove_snippet(&mut self, id: u64) -> bool {
        if self.snippet_ids.remove(&id) { self.clips.remove(&id).is_some() } else { false }
    }

    pub(super) fn remove(&mut self, id: u64) -> bool { self.remove_inner(id).is_some() }

    fn remove_inner(&mut self, id: u64) -> Option<ClipEntry> {
        if let Some(id) = self.snippet_ids.get(&id) {
            return self.clips.get(id).cloned();
        }

        for kind in ClipboardKind::all_kinds().map(usize::from) {
            if Some(id) == self.current_clips[kind] {
                self.current_clips[kind] = None;
            }
        }

        if let Some(clip) = self.clips.remove(&id) {
            let _id = self.timestamp_to_id.remove(&clip.timestamp());
            Some(clip)
        } else {
            None
        }
    }

    pub(super) fn clear(&mut self) {
        self.timestamp_to_id.retain(|_, id| self.snippet_ids.contains(id));
        self.current_clips = [None; ClipboardKind::MAX_LENGTH];
        self.clips.retain(|id, _| self.snippet_ids.contains(id));
        self.notification.on_history_cleared();
    }

    pub(super) fn replace(&mut self, old_id: u64, data: &[u8], mime: &mime::Mime) -> (bool, u64) {
        let kind = self.remove_inner(old_id).map_or(ClipboardKind::Primary, |clip| clip.kind());
        ClipEntry::new(data, mime, kind, None).map_or((false, old_id), |entry| {
            let new_id = entry.id();
            let _ = self.insert_inner(entry);
            (true, new_id)
        })
    }

    pub(super) fn prepare_mark(
        &mut self,
        id: u64,
        clipboard_kind: ClipboardKind,
    ) -> Option<ClipEntry> {
        let clip = self.clips.get_mut(&id)?;
        clip.mark(clipboard_kind);
        Some(clip.clone())
    }

    pub(super) fn is_snippet(&self, id: u64) -> bool { self.snippet_ids.contains(&id) }
}

#[cfg(test)]
pub(super) const DEFAULT_CAPACITY: usize = 40;

#[cfg(test)]
pub(super) const fn channel_capacity() -> usize { CLIP_EVENT_CHANNEL_CAPACITY }
