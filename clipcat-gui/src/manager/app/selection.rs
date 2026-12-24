use std::collections::HashSet;

use clipcat_base::ClipEntryMetadata;

pub(super) fn is_multi(ids: &HashSet<u64>) -> bool { !ids.is_empty() }

pub(super) fn is_selected(anchor: Option<u64>, ids: &HashSet<u64>, id: u64) -> bool {
    if is_multi(ids) { ids.contains(&id) } else { anchor == Some(id) }
}

pub(super) fn count(anchor: Option<u64>, ids: &HashSet<u64>) -> usize {
    if is_multi(ids) { ids.len() } else { usize::from(anchor.is_some()) }
}

pub(super) fn ordered_ids(
    anchor: Option<u64>,
    ids: &HashSet<u64>,
    clips: &[ClipEntryMetadata],
) -> Vec<u64> {
    clips.iter().map(|clip| clip.id).filter(|id| is_selected(anchor, ids, *id)).collect()
}

pub(super) fn select_single(anchor: &mut Option<u64>, ids: &mut HashSet<u64>, id: u64) {
    ids.clear();
    *anchor = Some(id);
}

pub(super) fn toggle(anchor: &mut Option<u64>, ids: &mut HashSet<u64>, id: u64) {
    if !is_multi(ids)
        && let Some(current) = *anchor
    {
        let _ = ids.insert(current);
    }
    if ids.remove(&id) {
        // removed
    } else {
        let _ = ids.insert(id);
    }
    if ids.len() <= 1 {
        let remaining = ids.iter().copied().next();
        ids.clear();
        *anchor = remaining.or(Some(id));
    } else {
        *anchor = Some(id);
    }
}

pub(super) fn select_range(
    anchor: &mut Option<u64>,
    ids: &mut HashSet<u64>,
    to: u64,
    clips: &[ClipEntryMetadata],
) {
    let Some(start) = anchor.and_then(|id| clips.iter().position(|clip| clip.id == id)) else {
        select_single(anchor, ids, to);
        return;
    };
    let Some(end) = clips.iter().position(|clip| clip.id == to) else {
        return;
    };
    set_range(ids, clips, start, end);
}

pub(super) fn extend_range(
    anchor: &mut Option<u64>,
    ids: &mut HashSet<u64>,
    clips: &[ClipEntryMetadata],
    delta: isize,
) {
    if clips.is_empty() {
        return;
    }
    let Some(start) = anchor.and_then(|id| clips.iter().position(|clip| clip.id == id)) else {
        select_single(anchor, ids, clips[0].id);
        return;
    };
    let min_selected = clips
        .iter()
        .enumerate()
        .filter(|(_, clip)| is_selected(*anchor, ids, clip.id))
        .map(|(index, _)| index)
        .min()
        .unwrap_or(start);
    let max_selected = clips
        .iter()
        .enumerate()
        .filter(|(_, clip)| is_selected(*anchor, ids, clip.id))
        .map(|(index, _)| index)
        .max()
        .unwrap_or(start);
    let end = if delta.is_negative() {
        if max_selected > start { max_selected } else { min_selected }
    } else if min_selected < start {
        min_selected
    } else {
        max_selected
    };
    let next = end.saturating_add_signed(delta).clamp(0, clips.len().saturating_sub(1));
    set_range(ids, clips, start, next);
}

fn set_range(ids: &mut HashSet<u64>, clips: &[ClipEntryMetadata], start: usize, end: usize) {
    let (low, high) = if start <= end { (start, end) } else { (end, start) };
    *ids = clips[low..=high].iter().map(|clip| clip.id).collect();
    if ids.len() <= 1 {
        ids.clear();
    }
}

pub(super) fn select_all(
    anchor: &mut Option<u64>,
    ids: &mut HashSet<u64>,
    clips: &[ClipEntryMetadata],
) {
    *ids = clips.iter().map(|clip| clip.id).collect();
    if ids.len() <= 1 {
        ids.clear();
    }
    *anchor = clips.first().map(|clip| clip.id);
}

pub(super) fn clear_multi(
    anchor: &mut Option<u64>,
    ids: &mut HashSet<u64>,
    clips: &[ClipEntryMetadata],
) {
    ids.clear();
    if anchor.is_none_or(|id| !clips.iter().any(|clip| clip.id == id)) {
        *anchor = clips.first().map(|clip| clip.id);
    }
}

pub(super) fn prune(anchor: &mut Option<u64>, ids: &mut HashSet<u64>, clips: &[ClipEntryMetadata]) {
    let valid: HashSet<u64> = clips.iter().map(|clip| clip.id).collect();
    ids.retain(|id| valid.contains(id));
    if ids.len() <= 1 {
        ids.clear();
    }
    if anchor.is_none_or(|id| !valid.contains(&id)) {
        *anchor = clips
            .iter()
            .map(|clip| clip.id)
            .find(|id| ids.contains(id))
            .or_else(|| clips.first().map(|clip| clip.id));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use clipcat_base::{ClipEntryMetadata, ClipboardKind};
    use time::macros::datetime;

    use super::{
        clear_multi, count, extend_range, is_multi, is_selected, ordered_ids, prune, select_all,
        select_range, select_single, toggle,
    };

    fn clips() -> Vec<ClipEntryMetadata> {
        let timestamp = datetime!(2026-01-01 00:00:00 UTC);
        [10_u64, 20, 30, 40]
            .into_iter()
            .map(|id| ClipEntryMetadata {
                id,
                kind: ClipboardKind::Clipboard,
                timestamp,
                mime: mime::TEXT_PLAIN_UTF_8,
                preview: format!("clip-{id}"),
                origin: 0i32.into(),
                snippet: None,
            })
            .collect()
    }

    #[test]
    fn toggle_builds_and_collapses_multi_selection() {
        let clips = clips();
        let mut anchor = Some(10);
        let mut ids = HashSet::new();

        toggle(&mut anchor, &mut ids, 30);
        assert!(is_multi(&ids));
        assert_eq!(count(anchor, &ids), 2);
        assert_eq!(ordered_ids(anchor, &ids, &clips), vec![10, 30]);

        toggle(&mut anchor, &mut ids, 20);
        assert_eq!(ordered_ids(anchor, &ids, &clips), vec![10, 20, 30]);

        toggle(&mut anchor, &mut ids, 10);
        assert_eq!(ordered_ids(anchor, &ids, &clips), vec![20, 30]);

        toggle(&mut anchor, &mut ids, 20);
        assert!(!is_multi(&ids));
        assert_eq!(ordered_ids(anchor, &ids, &clips), vec![30]);
    }

    #[test]
    fn select_range_follows_display_order() {
        let clips = clips();
        let mut anchor = Some(30);
        let mut ids = HashSet::new();

        select_range(&mut anchor, &mut ids, 10, &clips);
        assert_eq!(ordered_ids(anchor, &ids, &clips), vec![10, 20, 30]);

        select_range(&mut anchor, &mut ids, 40, &clips);
        assert_eq!(ordered_ids(anchor, &ids, &clips), vec![30, 40]);
    }

    #[test]
    fn extend_range_keeps_anchor_and_grows_in_direction() {
        let clips = clips();
        let mut anchor = Some(20);
        let mut ids = HashSet::new();

        extend_range(&mut anchor, &mut ids, &clips, 1);
        assert_eq!(anchor, Some(20));
        assert_eq!(ordered_ids(anchor, &ids, &clips), vec![20, 30]);

        extend_range(&mut anchor, &mut ids, &clips, 1);
        assert_eq!(ordered_ids(anchor, &ids, &clips), vec![20, 30, 40]);

        extend_range(&mut anchor, &mut ids, &clips, -1);
        assert_eq!(ordered_ids(anchor, &ids, &clips), vec![20, 30]);

        for _ in 0..5 {
            extend_range(&mut anchor, &mut ids, &clips, -1);
        }
        assert_eq!(ordered_ids(anchor, &ids, &clips), vec![10, 20]);
    }

    #[test]
    fn select_all_and_clear_multi() {
        let clips = clips();
        let mut anchor = Some(10);
        let mut ids = HashSet::new();

        select_all(&mut anchor, &mut ids, &clips);
        assert_eq!(ordered_ids(anchor, &ids, &clips), vec![10, 20, 30, 40]);

        clear_multi(&mut anchor, &mut ids, &clips);
        assert!(!is_multi(&ids));
        assert_eq!(ordered_ids(anchor, &ids, &clips), vec![10]);
    }

    #[test]
    fn prune_removes_removed_ids_and_updates_anchor() {
        let clips = clips();
        let mut anchor = Some(10);
        let mut ids = HashSet::from([10, 20, 99]);

        prune(&mut anchor, &mut ids, &clips);
        assert_eq!(ordered_ids(anchor, &ids, &clips), vec![10, 20]);

        select_single(&mut anchor, &mut ids, 99);
        prune(&mut anchor, &mut ids, &clips);
        assert_eq!(anchor, Some(10));
        assert!(is_selected(anchor, &ids, 10));
    }
}
