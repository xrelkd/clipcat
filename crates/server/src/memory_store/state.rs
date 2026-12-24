use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};

use clipcat_base::{
    ClipEntry, ClipEntryCategory, ClipEntryMetadata, ClipSnippetMeta, ClipboardContent,
    ClipboardKind,
};
use time::OffsetDateTime;
use tokio::sync::broadcast;

use crate::{
    memory_store::{ClipStoreEvent, config},
    platform_clipboard::PlatformClipboard,
    snippets::LoadedSnippet,
};

const CLIP_EVENT_CHANNEL_CAPACITY: usize = 64;

pub(super) struct ClipStoreState {
    platform_clipboard: Arc<dyn PlatformClipboard>,

    primary_threshold: time::Duration,

    max_incremental_change_chars: Option<usize>,

    capacity: usize,

    clips: HashMap<u64, ClipEntry>,

    current_clips: [Option<u64>; ClipboardKind::MAX_LENGTH],

    timestamp_to_id: BTreeMap<OffsetDateTime, u64>,

    snippet_meta: HashMap<u64, ClipSnippetMeta>,

    clip_sender: broadcast::Sender<ClipStoreEvent>,
}

impl ClipStoreState {
    pub(super) fn new(
        platform_clipboard: Arc<dyn PlatformClipboard>,
        config: config::Config,
    ) -> Self {
        let (clip_sender, _) = broadcast::channel(CLIP_EVENT_CHANNEL_CAPACITY);
        let config::Config { capacity, primary_threshold, max_incremental_change_chars } = config;
        Self {
            platform_clipboard,
            primary_threshold,
            max_incremental_change_chars,
            capacity,
            clips: HashMap::new(),
            current_clips: [None; ClipboardKind::MAX_LENGTH],
            timestamp_to_id: BTreeMap::new(),
            snippet_meta: HashMap::new(),
            clip_sender,
        }
    }

    pub(super) fn subscribe(&self) -> broadcast::Receiver<ClipStoreEvent> {
        self.clip_sender.subscribe()
    }

    pub(super) const fn capacity(&self) -> usize { self.capacity }

    pub(super) fn platform_clipboard(&self) -> Arc<dyn PlatformClipboard> {
        self.platform_clipboard.clone()
    }

    pub(super) fn import(&mut self, clips: &[ClipEntry]) { self.import_iter(clips.iter()); }

    pub(super) fn import_iter<'a>(&mut self, clips_iter: impl Iterator<Item = &'a ClipEntry>) {
        // Keep existing snippets; only replace non-snippet history entries.
        let snippet_entries: Vec<ClipEntry> = self
            .clips
            .values()
            .filter(|clip| self.snippet_meta.contains_key(&clip.id()))
            .cloned()
            .collect();

        self.clips.clear();
        self.timestamp_to_id.clear();
        self.current_clips = [None; ClipboardKind::MAX_LENGTH];

        for clip in snippet_entries {
            let (id, timestamp) = (clip.id(), clip.timestamp());
            let _ = self.timestamp_to_id.insert(timestamp, id);
            drop(self.clips.insert(id, clip));
        }
        for clip in clips_iter {
            let (id, timestamp) = (clip.id(), clip.timestamp());
            let _ = self.timestamp_to_id.insert(timestamp, id);
            drop(self.clips.insert(id, clip.clone()));
        }

        self.remove_oldest();
    }

    pub(super) fn insert_snippets(&mut self, snippets: &[LoadedSnippet]) {
        for snippet in snippets {
            let (id, timestamp) = (snippet.entry.id(), snippet.entry.timestamp());
            let _ = self.timestamp_to_id.insert(timestamp, id);
            drop(self.clips.insert(id, snippet.entry.clone()));
            drop(self.snippet_meta.insert(id, snippet.meta.clone()));
        }

        self.remove_oldest();
    }

    pub(super) fn insert_snippet(&mut self, snippet: LoadedSnippet) -> u64 {
        let (id, timestamp) = (snippet.entry.id(), snippet.entry.timestamp());
        let _ = self.timestamp_to_id.insert(timestamp, id);
        let entry = snippet.entry.clone();
        let category = ClipEntryCategory::Snippet(snippet.meta.clone());
        drop(self.clips.insert(id, snippet.entry));
        drop(self.snippet_meta.insert(id, snippet.meta));
        self.remove_oldest();
        let _unused = self.clip_sender.send(ClipStoreEvent::Inserted { entry, category });
        id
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
        self.iter()
            .map(|entry| {
                let category = self
                    .snippet_meta
                    .get(&entry.id())
                    .cloned()
                    .map_or(ClipEntryCategory::Normal, ClipEntryCategory::Snippet);
                entry.metadata(Some(preview_length), category)
            })
            .collect()
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &ClipEntry> { self.clips.values() }

    pub(super) fn get(&self, id: u64) -> Option<ClipEntry> { self.clips.get(&id).cloned() }

    pub(super) fn get_current_clip(&self, kind: ClipboardKind) -> Option<ClipEntry> {
        self.current_clips[usize::from(kind)].and_then(|id| self.clips.get(&id).cloned())
    }

    pub(super) fn insert(&mut self, data: ClipEntry) -> u64 { self.insert_inner(data, true) }

    fn insert_inner(&mut self, entry: ClipEntry, emit_event: bool) -> u64 {
        if let Some(id) = self.current_clips[usize::from(entry.kind())]
            && let ClipboardContent::Plaintext(text) = entry.as_ref()
            && let Some(current_clip) = self.clips.get(&id)
            && entry.timestamp() - current_clip.timestamp() < self.primary_threshold
            && let ClipboardContent::Plaintext(current_text) = current_clip.as_ref()
        {
            let text = text.as_str();
            let current_text = current_text.as_str();
            let (short, long) = if text.len() <= current_text.len() {
                (text, current_text)
            } else {
                (current_text, text)
            };
            let char_diff = long.chars().count().saturating_sub(short.chars().count());
            let within_char_limit =
                self.max_incremental_change_chars.is_none_or(|limit| char_diff <= limit);
            let is_incremental_selection =
                within_char_limit && (long.starts_with(short) || long.ends_with(short));
            if is_incremental_selection && let Some(clip) = self.clips.remove(&id) {
                let removed_id = clip.id();
                let _id = self.timestamp_to_id.remove(&clip.timestamp());
                if emit_event {
                    let _unused = self.clip_sender.send(ClipStoreEvent::Removed { id: removed_id });
                }
            }
        }

        let (id, timestamp) = (entry.id(), entry.timestamp());
        self.current_clips[usize::from(entry.kind())] = Some(id);
        drop(self.clips.insert(id, entry.clone()));
        let _unused = self.timestamp_to_id.insert(timestamp, id);
        self.remove_oldest();
        if emit_event {
            let _unused = self
                .clip_sender
                .send(ClipStoreEvent::Inserted { entry, category: ClipEntryCategory::Normal });
        }
        id
    }

    pub(super) fn len(&self) -> usize { self.clips.len() }

    pub(super) fn is_empty(&self) -> bool { self.clips.is_empty() }

    fn remove_oldest(&mut self) {
        if self.is_empty() {
            return;
        }

        let snippet_count = self.snippet_meta.len();
        let now = OffsetDateTime::now_utc();

        while self.clips.len() > self.capacity + snippet_count {
            if let Some((timestamp, id)) = self.timestamp_to_id.pop_first() {
                if self.snippet_meta.contains_key(&id) {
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

    pub(super) fn remove(&mut self, id: u64) -> bool {
        let removed = self.remove_inner(id, true).is_some();
        if removed {
            let _unused = self.clip_sender.send(ClipStoreEvent::Removed { id });
        }
        removed
    }

    pub(super) fn remove_batch(&mut self, ids: &[u64]) -> Vec<u64> {
        let mut removed = Vec::new();
        for &id in ids {
            if self.remove_inner(id, false).is_some() {
                removed.push(id);
            }
        }
        if !removed.is_empty() {
            let _unused =
                self.clip_sender.send(ClipStoreEvent::BatchRemoved { ids: removed.clone() });
        }
        removed
    }

    fn remove_inner(&mut self, id: u64, allow_snippet: bool) -> Option<ClipEntry> {
        let is_snippet = self.snippet_meta.contains_key(&id);
        if is_snippet && !allow_snippet {
            return None;
        }
        if is_snippet {
            drop(self.snippet_meta.remove(&id));
        } else {
            for kind in ClipboardKind::all_kinds().map(usize::from) {
                if Some(id) == self.current_clips[kind] {
                    self.current_clips[kind] = None;
                }
            }
        }

        if let Some(clip) = self.clips.remove(&id) {
            let _id = self.timestamp_to_id.remove(&clip.timestamp());
            Some(clip)
        } else {
            drop(self.snippet_meta.remove(&id));
            None
        }
    }

    pub(super) fn clear(&mut self) {
        self.timestamp_to_id.retain(|_, id| self.snippet_meta.contains_key(id));
        self.current_clips = [None; ClipboardKind::MAX_LENGTH];
        self.clips.retain(|id, _| self.snippet_meta.contains_key(id));
        let _unused = self.clip_sender.send(ClipStoreEvent::Cleared);
    }

    pub(super) fn replace(&mut self, old_id: u64, data: &[u8], mime: &mime::Mime) -> (bool, u64) {
        let Some(old_clip) = self.clips.get(&old_id).cloned() else {
            return (false, old_id);
        };
        if self.snippet_meta.contains_key(&old_id) {
            return (false, old_id);
        }

        let kind = old_clip.kind();
        let Ok(new_entry) = ClipEntry::new(data, mime, kind, None) else {
            return (false, old_id);
        };

        drop(self.remove_inner(old_id, false));
        let new_id = new_entry.id();
        let _ = self.insert_inner(new_entry.clone(), false);
        let _unused = self.clip_sender.send(ClipStoreEvent::Replaced {
            old_id,
            new_entry,
            category: ClipEntryCategory::Normal,
        });
        (true, new_id)
    }

    pub(super) fn replace_snippet(&mut self, old_id: u64, snippet: LoadedSnippet) -> (bool, u64) {
        if !self.snippet_meta.contains_key(&old_id) {
            return (false, old_id);
        }

        let Some(_old_clip) = self.clips.get(&old_id).cloned() else {
            return (false, old_id);
        };

        let new_entry = snippet.entry.clone();
        let new_id = new_entry.id();
        let category = ClipEntryCategory::Snippet(snippet.meta.clone());

        // Remove old snippet entry (including meta).
        drop(self.remove_inner(old_id, true));
        drop(self.snippet_meta.remove(&old_id));

        let (id, timestamp) = (new_entry.id(), new_entry.timestamp());
        let _ = self.timestamp_to_id.insert(timestamp, id);
        drop(self.clips.insert(id, new_entry.clone()));
        drop(self.snippet_meta.insert(id, snippet.meta));
        self.remove_oldest();

        let _unused =
            self.clip_sender.send(ClipStoreEvent::Replaced { old_id, new_entry, category });
        (true, new_id)
    }

    pub(super) fn prepare_mark(
        &mut self,
        id: u64,
        clipboard_kind: ClipboardKind,
    ) -> Option<ClipEntry> {
        let clip = self.clips.get_mut(&id)?;
        clip.mark(clipboard_kind);
        self.current_clips[usize::from(clipboard_kind)] = Some(id);
        Some(clip.clone())
    }

    pub(super) fn emit_marked(&self, id: u64, kind: ClipboardKind) {
        let _unused = self.clip_sender.send(ClipStoreEvent::Marked { id, kind });
    }

    pub(super) fn is_snippet(&self, id: u64) -> bool { self.snippet_meta.contains_key(&id) }
}

#[cfg(test)]
pub(super) const fn channel_capacity() -> usize { CLIP_EVENT_CHANNEL_CAPACITY }
