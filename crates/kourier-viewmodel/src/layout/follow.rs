//! What the App does with the layout beside its operations: the effects that make a source show
//! a layout, the follow-up of what the source settled by itself (a chat deleted or merged), the
//! debug check that both agree, and the layout a start restores. Below the seam: the Qt layer
//! only applies what is decided here. Ids only; nothing is logged.

use kourier_model::{ConversationId, MessageId};

use super::{Effects, Layout, PaneOp, Place, TabId, TabKind};
use crate::{Changes, UiSource};

/// Every chat a group shows.
pub fn shown_chats(l: &Layout) -> Vec<ConversationId> {
    l.groups.iter().filter_map(|g| g.pane_chat()).collect()
}

/// The effects that make a source with no pane show `l`: one `Show` per group in reading
/// order, then the focus.
pub fn effects_of(l: &Layout) -> Effects {
    let mut fx = Vec::new();
    for g in l.reading_order() {
        if let Some(group) = l.group(g)
            && let Some(conv) = group.pane_chat()
        {
            fx.push(PaneOp::Show {
                slot: group.slot,
                conv,
                place: Place::Newest,
            });
        }
    }
    if !fx.is_empty() {
        fx.push(PaneOp::Focus {
            slot: l.focus_slot(),
        });
    }
    fx
}

/// Carries the effects out on the source through the slot API and returns what the source
/// changed. `at` is the message a search hit opens at: it replaces the place of the first
/// `Show`.
pub fn carry_out(src: &mut dyn UiSource, fx: &[PaneOp], at: Option<MessageId>) -> Changes {
    let mut changes = Changes::default();
    let mut at = at;
    for op in fx {
        let ch = match *op {
            PaneOp::Show { slot, conv, place } => {
                let place = at.take().or(match place {
                    Place::Newest => None,
                    Place::At { message, .. } => Some(message),
                });
                src.open_in_pane(slot, conv, place)
            }
            PaneOp::Drop { slot } => src.close_pane(slot),
            PaneOp::Focus { slot } => src.focus_pane(slot),
        };
        changes.merge(ch);
    }
    changes
}

/// A chat the source no longer shows (deleted, merged away, its account gone) leaves the
/// layout: its tab closes. Does NOT carry the effects out: the source settled its panes
/// already. Returns whether the layout changed.
pub fn follow_source(l: &mut Layout, src: &dyn UiSource) -> bool {
    let mut changed = false;
    for conv in shown_chats(l) {
        if !src.is_open(conv) {
            let _ = l.forget(conv);
            changed = true;
        }
    }
    changed
}

/// A merge the source settled: the layout renames or closes the tab to follow it (the effects
/// are not carried out; the Qt side switches or opens by its own steps).
pub fn follow_merge(l: &mut Layout, from: ConversationId, into: ConversationId) {
    let _ = l.merged(from, into);
}

/// The chats the layout shows against the chats the source shows (both sorted), and the
/// focused slot when the focused group shows a chat, for a debug assertion: equal after every
/// change. A source with no panes at all (it reports none) is not judged. `Err` carries what
/// differs: the two chat lists, or the two focused slots.
pub fn drift(l: &Layout, src: &dyn UiSource) -> Option<(Vec<i64>, Vec<i64>)> {
    let theirs = src.panes();
    if theirs.is_empty() {
        return None;
    }
    let mut ours: Vec<i64> = shown_chats(l).iter().map(|c| c.0).collect();
    let mut chats: Vec<i64> = theirs.iter().map(|(_, c)| c.0).collect();
    ours.sort_unstable();
    chats.sort_unstable();
    if ours != chats {
        return Some((ours, chats));
    }
    // The focused slot: only when the focused group shows a chat (else the source keeps the
    // pane it had in hand, which the layout does not name).
    let here = i64::from(src.active_pane());
    match l.focus_slot() {
        Some(slot) if i64::from(slot) != here => Some((vec![i64::from(slot)], vec![here])),
        _ => None,
    }
}

/// The layout a start restores: the saved `layout` text when it reads, else the old
/// `open-chat`, `split-chat`, `split-width` preferences once. `usable` says that a chat exists
/// and its account is shown: a chat tab of another chat closes, a group left empty goes. Only
/// chat tabs, Settings and the details tab (a person's or a group's page: its page is asked for again, at its bottom level) are restored (viewers and the search results belong to the run); the focus is as saved.
pub fn restored(
    saved: &str,
    open_chat: i64,
    split_chat: i64,
    split_width: f64,
    usable: impl Fn(ConversationId) -> bool,
) -> Layout {
    let mut l = if saved.is_empty() {
        None
    } else {
        Layout::from_saved(saved, &usable)
    }
    .unwrap_or_else(|| Layout::from_old(open_chat, split_chat, split_width, &usable));
    let others: Vec<TabId> = l
        .groups
        .iter()
        .flat_map(|g| g.tabs.iter())
        .filter(|t| t.kind.chat().is_none() && t.kind != TabKind::Settings && !t.kind.is_details())
        .map(|t| t.id)
        .collect();
    for id in others {
        let _ = l.close(id);
    }
    l.closed.clear();
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{At, How};

    fn c(n: i64) -> ConversationId {
        ConversationId(n)
    }

    /// The whole saved layout comes back: groups, tabs, the active tab and the pin state of
    /// each, the focused group, the dividers; chats that are not usable close, a group left
    /// empty goes, and the pages that have no view yet are not restored.
    #[test]
    fn a_saved_layout_is_restored_whole() {
        let mut l = Layout::default();
        l.open(TabKind::Chat(c(1)), How::Pinned, At::Focused);
        l.open(TabKind::Chat(c(2)), How::Preview, At::Focused);
        l.open(TabKind::Chat(c(3)), How::Pinned, At::Beside);
        l.open(TabKind::Settings, How::Pinned, At::Focused);
        l.open(
            TabKind::Chat(c(4)),
            How::Pinned,
            At::Group(l.reading_order()[0]),
        );
        let first = l.reading_order()[0];
        let _ = l.focus(first);
        let text = l.to_saved();
        let r = restored(&text, 0, 0, 0.5, |_| true);
        r.check().expect("valid");
        assert_eq!(r.groups.len(), 2);
        let chats: Vec<Vec<i64>> = r
            .reading_order()
            .iter()
            .map(|g| {
                r.group(*g)
                    .expect("group")
                    .tabs
                    .iter()
                    .filter_map(|t| t.kind.chat().map(|c| c.0))
                    .collect()
            })
            .collect();
        assert_eq!(chats, [vec![1, 2, 4], vec![3]]);
        assert!(
            r.groups
                .iter()
                .flat_map(|g| &g.tabs)
                .all(|t| t.kind.chat().is_some() || t.kind == TabKind::Settings)
        );
        // Settings is kept in its group and place (after the chat that was active when it opened).
        let g = r.reading_order()[1];
        let kinds: Vec<Option<i64>> = r
            .group(g)
            .expect("group")
            .tabs
            .iter()
            .map(|t| t.kind.chat().map(|c| c.0))
            .collect();
        assert_eq!(kinds, [Some(3), None]);
        assert_eq!(r.focused, r.reading_order()[0]);
        // A chat that is gone closes its tab; a group left empty goes (one that still holds Settings stays).
        let r = restored(&text, 0, 0, 0.5, |chat| chat != c(3));
        r.check().expect("valid");
        assert_eq!(r.groups.len(), 2);
        assert_eq!(r.group(r.reading_order()[1]).expect("group").tabs.len(), 1);
        let mut gone = Layout::default();
        gone.open(TabKind::Chat(c(3)), How::Pinned, At::Focused);
        let r = restored(&gone.to_saved(), 0, 0, 0.5, |chat| chat != c(3));
        assert_eq!(r.groups.len(), 1);
        // Old keys: read once when nothing is saved or the text is bad.
        let r = restored("not json", 8, 9, 0.4, |_| true);
        assert_eq!(shown_chats(&r).len(), 2);
        assert!(restored("", 0, 0, 0.5, |_| true).groups[0].tabs.is_empty());
    }

    #[test]
    fn a_source_that_reports_panes_is_followed_and_one_that_reports_none_is_not_judged() {
        use crate::EmptySource;
        let mut l = Layout::default();
        l.open(TabKind::Chat(c(1)), How::Pinned, At::Focused);
        l.open(TabKind::Chat(c(2)), How::Pinned, At::Beside);
        let src = EmptySource::new(0);
        assert!(!follow_source(&mut l, &src));
        assert!(drift(&l, &src).is_none());
        follow_merge(&mut l, c(1), c(2));
        l.check().expect("valid");
        assert_eq!(shown_chats(&l), [c(2)]);
        assert_eq!(effects_of(&l).len(), 2);
    }
}
