//! The operations on a layout. Each one that can change what the panes show goes through
//! `track`, which compares the panes before and after and returns only the real changes.

use super::{
    CLOSED_KEPT, ClosedTab, Edge, Effects, Group, GroupId, Layout, MAX_GROUPS, PaneOp, Place,
    SideView, Tab, TabId, TabKind,
};
use crate::layout::tree::Edge4;
use kourier_model::{AccountId, AttachmentId, ConversationId, MessageId, UserId};

/// How `open` makes the tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum How {
    /// As the group's preview tab (replaces the group's preview in place).
    Preview,
    /// As a pinned tab (an explicit choice, such as Open to the Side).
    Pinned,
}

/// Where `open` puts a tab that has none yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum At {
    /// The focused group.
    Focused,
    /// The group after the focused one in reading order, else a new group at its right.
    Beside,
    /// A named group (the focused one when it is gone).
    Group(GroupId),
    /// A new group at this edge of the named group.
    Edge(GroupId, Edge4),
}

/// The order of `cycle`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Order {
    /// Most recently used first (Ctrl+Tab).
    Mru,
    /// Tab-row order.
    Position,
}

struct PaneState {
    shown: [Option<ConversationId>; MAX_GROUPS],
    focus: Option<u8>,
}

impl Layout {
    fn pane_state(&self) -> PaneState {
        let mut shown = [None; MAX_GROUPS];
        for g in &self.groups {
            shown[g.slot as usize] = g.pane_chat();
        }
        PaneState {
            shown,
            focus: self.focus_slot(),
        }
    }

    /// Runs a change and returns the pane operations it caused: the drops, then the shows, then
    /// the focus when it moved. A shown tab's saved place is used once. The shows come in an
    /// order the source can carry out: it refuses a chat another pane still shows
    /// (`CoreSource::open_in_pane`), so the pane a chat leaves is shown its next chat BEFORE the
    /// chat's new pane opens it (a tab moved into a group of a lower slot while its own group
    /// kept other tabs was refused, and `follow_source` then closed it); a ring of panes that
    /// trade chats is broken by a drop.
    fn track(&mut self, change: impl FnOnce(&mut Layout)) -> Effects {
        let before = self.pane_state();
        change(self);
        let after = self.pane_state();
        let mut ops = Vec::new();
        for slot in 0..MAX_GROUPS {
            if before.shown[slot].is_some() && after.shown[slot].is_none() {
                ops.push(PaneOp::Drop { slot: slot as u8 });
            }
        }
        let mut shows = Vec::new();
        for slot in 0..MAX_GROUPS {
            let Some(conv) = after.shown[slot] else {
                continue;
            };
            if before.shown[slot] == Some(conv) {
                continue;
            }
            let place = self
                .groups
                .iter_mut()
                .find(|g| g.slot as usize == slot)
                .and_then(|g| {
                    let active = g.active;
                    g.tabs
                        .iter_mut()
                        .find(|t| t.id == active)
                        .and_then(|t| t.place.take())
                })
                .unwrap_or(Place::Newest);
            shows.push((slot, conv, place));
        }
        // What the source's panes hold while the operations are carried out in order.
        let mut held = before.shown;
        for (slot, now) in held.iter_mut().zip(after.shown) {
            if now.is_none() {
                *slot = None;
            }
        }
        let mut ordered = Vec::with_capacity(shows.len());
        while !shows.is_empty() {
            let free = shows.iter().position(|&(slot, conv, _)| {
                held.iter()
                    .enumerate()
                    .all(|(s, c)| s == slot || *c != Some(conv))
            });
            if let Some(i) = free {
                let (slot, conv, place) = shows.remove(i);
                held[slot] = Some(conv);
                ordered.push(PaneOp::Show {
                    slot: slot as u8,
                    conv,
                    place,
                });
            } else {
                // Every show left waits for another: the pane that holds the first one's chat
                // is dropped first, then shown its own chat like a new pane.
                let (slot, conv, _) = shows[0];
                let Some(h) = (0..MAX_GROUPS).find(|&s| s != slot && held[s] == Some(conv)) else {
                    break;
                };
                held[h] = None;
                ops.push(PaneOp::Drop { slot: h as u8 });
            }
        }
        ops.extend(ordered);
        if before.focus != after.focus {
            ops.push(PaneOp::Focus { slot: after.focus });
        }
        ops
    }

    fn alloc_slot(&self) -> u8 {
        (0..MAX_GROUPS as u8)
            .find(|s| self.groups.iter().all(|g| g.slot != *s))
            .expect("fewer than eight groups")
    }

    /// A new empty group at an edge of `target`; `None` at the ninth.
    fn add_group_at(&mut self, target: GroupId, edge: Edge4) -> Option<GroupId> {
        if !self.can_add_group() {
            return None;
        }
        let target = if self.group(target).is_some() {
            target
        } else {
            self.focused
        };
        let id = GroupId(self.next_group);
        self.next_group += 1;
        let slot = self.alloc_slot();
        if !self.root.insert_at_edge(target, id, edge) {
            return None;
        }
        self.groups.push(Group {
            id,
            slot,
            tabs: Vec::new(),
            active: TabId::NONE,
            mru: Vec::new(),
        });
        Some(id)
    }

    fn new_tab(&mut self, kind: TabKind, preview: bool) -> Tab {
        let id = TabId(self.next_tab);
        self.next_tab += 1;
        Tab {
            id,
            kind,
            preview,
            place: None,
            origin: None,
            title: String::new(),
            icon: String::new(),
            from: None,
        }
    }

    fn set_active(&mut self, g: GroupId, t: TabId) {
        if let Some(group) = self.group_mut(g) {
            group.active = t;
            group.mru.retain(|m| *m != t);
            group.mru.insert(0, t);
        }
    }

    /// Puts a tab into a group at `index` (after the active tab when `None`) and shows it.
    fn insert_tab(&mut self, g: GroupId, tab: Tab, index: Option<usize>) {
        let id = tab.id;
        let Some(group) = self.group_mut(g) else {
            return;
        };
        let at = match index {
            Some(i) => i.min(group.tabs.len()),
            None => group
                .tabs
                .iter()
                .position(|t| t.id == group.active)
                .map_or(group.tabs.len(), |p| p + 1),
        };
        group.tabs.insert(at, tab);
        self.set_active(g, id);
    }

    /// Takes a tab out of its group and picks the group's next active tab (the most recently
    /// used). The group stays, perhaps empty.
    fn take_tab(&mut self, id: TabId) -> Option<(GroupId, usize, Tab)> {
        let group = self
            .groups
            .iter_mut()
            .find(|g| g.tabs.iter().any(|t| t.id == id))?;
        let idx = group.tabs.iter().position(|t| t.id == id)?;
        let tab = group.tabs.remove(idx);
        group.mru.retain(|m| *m != id);
        if group.active == id {
            group.active = group.mru.first().copied().unwrap_or(TabId::NONE);
        }
        Some((group.id, idx, tab))
    }

    /// Removes a group from the tree and the list (never the last one). Focus moves to the
    /// previous group in reading order, else the next.
    fn remove_group(&mut self, g: GroupId) {
        if self.groups.len() <= 1 || self.group(g).is_none() {
            return;
        }
        let order = self.root.leaves();
        if self.focused == g {
            let i = order.iter().position(|x| *x == g).unwrap_or(0);
            self.focused = if i > 0 { order[i - 1] } else { order[1] };
        }
        self.groups.retain(|x| x.id != g);
        self.root.remove_leaf(g);
    }

    fn drop_if_empty(&mut self, g: GroupId) {
        if self.group(g).is_some_and(|x| x.tabs.is_empty()) {
            self.remove_group(g);
        }
    }

    fn close_inner(&mut self, id: TabId, record: bool) {
        let Some((g, index, tab)) = self.take_tab(id) else {
            return;
        };
        // (A details tab needs its page asked for again: it is not brought back.)
        if record && tab.kind.is_lasting() && !tab.kind.is_details() {
            self.closed.push(ClosedTab {
                kind: tab.kind,
                group: g,
                index,
            });
            if self.closed.len() > CLOSED_KEPT {
                self.closed.remove(0);
            }
        }
        self.drop_if_empty(g);
    }

    fn resolve_target(&mut self, at: At) -> Option<GroupId> {
        let sole_empty = self.groups.len() == 1 && self.groups[0].tabs.is_empty();
        if sole_empty {
            return Some(self.focused);
        }
        match at {
            At::Focused => Some(self.focused),
            At::Group(g) => Some(if self.group(g).is_some() {
                g
            } else {
                self.focused
            }),
            At::Beside => {
                let order = self.root.leaves();
                let i = order.iter().position(|x| *x == self.focused)?;
                match order.get(i + 1) {
                    Some(next) => Some(*next),
                    None => self.add_group_at(self.focused, Edge4::Right),
                }
            }
            At::Edge(g, e) => self.add_group_at(g, e),
        }
    }

    /// Opens a kind of tab. When the kind already has a tab anywhere, that tab is revealed
    /// (activated, its group focused; `Pinned` also pins it) and `at` is ignored; a viewer takes
    /// the new message and attachment. Otherwise a tab is made: a preview replaces the target
    /// group's preview in place, any other goes right after the active tab. Refused (nothing
    /// changes) when a new group would be the ninth.
    pub fn open(&mut self, kind: TabKind, how: How, at: At) -> Effects {
        self.track(|l| {
            if let Some((g, t)) = l.find_kind(&kind) {
                if let Some(tab) = l
                    .group_mut(g)
                    .and_then(|gr| gr.tabs.iter_mut().find(|x| x.id == t))
                {
                    if matches!(kind, TabKind::Viewer { .. }) {
                        tab.kind = kind;
                    }
                    if how == How::Pinned {
                        tab.preview = false;
                    }
                }
                l.set_active(g, t);
                l.focused = g;
                return;
            }
            // The window holds one details tab: another one goes first (not remembered).
            if kind.is_details()
                && let Some((_, old)) = l.details_tab()
            {
                l.close_inner(old, false);
            }
            let Some(g) = l.resolve_target(at) else {
                return;
            };
            let tab = l.new_tab(kind, how == How::Preview);
            let preview_at = if tab.preview {
                l.group(g)
                    .and_then(|gr| gr.tabs.iter().position(|t| t.preview))
            } else {
                None
            };
            match preview_at {
                Some(pi) => {
                    let id = tab.id;
                    let gr = l.group_mut(g).expect("target exists");
                    let old = gr.tabs[pi].id;
                    gr.mru.retain(|m| *m != old);
                    gr.tabs[pi] = tab;
                    l.set_active(g, id);
                }
                None => l.insert_tab(g, tab, None),
            }
            l.focused = g;
        })
    }

    /// Opens Settings as a pinned tab after the focused group's active tab (VS Code's Settings editor); when
    /// the layout has the tab it is activated and its group focused, wherever it stands. The group's preview
    /// tab is left alone.
    pub fn open_settings(&mut self) -> Effects {
        self.open(TabKind::Settings, How::Pinned, At::Focused)
    }

    /// The details tab (a person's or a group's page), if the layout has one: its group and tab.
    pub fn details_tab(&self) -> Option<(GroupId, TabId)> {
        self.groups.iter().find_map(|g| {
            g.tabs
                .iter()
                .find(|t| t.kind.is_details())
                .map(|t| (g.id, t.id))
        })
    }

    /// The chat tab a details tab goes back to: its origin chat's tab, when it still exists.
    pub fn details_origin(&self) -> Option<(GroupId, TabId)> {
        let (_, t) = self.details_tab()?;
        let origin = self.tab(t)?.1.origin?;
        self.find_kind(&TabKind::Chat(origin))
    }

    /// Whether a request from chat `chat` STACKS on the details tab: the tab opened from that chat
    /// is shown in a group and the chat's own tab is shown in another one (both are on screen).
    pub fn details_stacks_for(&self, chat: ConversationId) -> bool {
        let Some((dg, dt)) = self.details_tab() else {
            return false;
        };
        let shown = self.group(dg).is_some_and(|g| g.active == dt);
        let from_chat = self.tab(dt).and_then(|(_, t)| t.origin) == Some(chat);
        let chat_elsewhere = self
            .groups
            .iter()
            .any(|g| g.id != dg && g.shown_chat() == Some(chat));
        shown && from_chat && chat_elsewhere
    }

    /// Opens a person's or a group's page (`kind`) as the window's one details tab, from chat
    /// `origin` (its Back shows that chat). The same page again is revealed where it stands. Any
    /// other details tab closes first, wherever it stood, and is not remembered for reopening.
    /// The new tab is the PREVIEW right after the origin chat's tab, in its group, shown and
    /// focused; the chat's own tab is pinned first when it is a preview (the group's one preview
    /// would otherwise be replaced by the page and Back would find no chat), and another preview
    /// of that group is replaced as an open of a preview does. Without an origin tab it opens in
    /// the focused group after its active tab.
    pub fn open_details(&mut self, kind: TabKind, origin: Option<ConversationId>) -> Effects {
        if !kind.is_details() {
            return Effects::new();
        }
        self.track(|l| {
            if let Some((g, t)) = l.find_kind(&kind) {
                l.set_active(g, t);
                l.focused = g;
                if let Some(tab) = l
                    .group_mut(g)
                    .and_then(|gr| gr.tabs.iter_mut().find(|x| x.id == t))
                {
                    tab.origin = origin;
                }
                return;
            }
            if let Some((_, old)) = l.details_tab() {
                l.close_inner(old, false);
            }
            let from = origin.and_then(|c| l.find_kind(&TabKind::Chat(c)));
            let g = from.map_or(l.focused, |(g, _)| g);
            if let Some((_, ct)) = from {
                l.pin_tab_quiet(ct);
            }
            let tab = l.new_tab(kind, true);
            let id = tab.id;
            let other_preview = l
                .group(g)
                .and_then(|gr| gr.tabs.iter().find(|t| t.preview).map(|t| t.id));
            if let Some(p) = other_preview {
                l.close_inner(p, false);
            }
            let after = from.and_then(|(_, ct)| {
                l.group(g)
                    .and_then(|gr| gr.tabs.iter().position(|t| t.id == ct))
                    .map(|i| i + 1)
            });
            l.insert_tab(g, tab, after);
            if let Some(tab) = l
                .group_mut(g)
                .and_then(|gr| gr.tabs.iter_mut().find(|x| x.id == id))
            {
                tab.origin = from.and(origin);
            }
            l.focused = g;
        })
    }

    /// Makes the existing details tab show another page (a person's page replaced by another
    /// person's page, as a sender's click does when no level lies below): the tab keeps its place
    /// and its origin. A page that is not a details kind, or no details tab: nothing.
    pub fn retarget_details(&mut self, kind: TabKind) -> Effects {
        if !kind.is_details() {
            return Effects::new();
        }
        self.track(|l| {
            if l.find_kind(&kind).is_some() {
                return;
            }
            if let Some((g, t)) = l.details_tab()
                && let Some(tab) = l
                    .group_mut(g)
                    .and_then(|gr| gr.tabs.iter_mut().find(|x| x.id == t))
            {
                tab.kind = kind;
            }
        })
    }

    /// Sets the chat a details tab goes back to (a restored tab learns it when its page has come).
    pub fn set_details_origin(&mut self, origin: Option<ConversationId>) {
        if let Some((g, t)) = self.details_tab()
            && let Some(tab) = self
                .group_mut(g)
                .and_then(|gr| gr.tabs.iter_mut().find(|x| x.id == t))
        {
            tab.origin = origin;
        }
    }

    /// Back at the details tab's bottom level: the origin chat's tab is shown and the details tab
    /// closes when it is a preview (a pinned one stays as a tab); with no origin tab the details
    /// tab closes. Nothing is remembered for reopening.
    pub fn details_back(&mut self) -> Effects {
        self.track(|l| {
            let Some((_, dt)) = l.details_tab() else {
                return;
            };
            let preview = l.tab(dt).is_some_and(|(_, t)| t.preview);
            match l.details_origin() {
                Some((og, ot)) => {
                    if preview {
                        l.close_inner(dt, false);
                    }
                    l.set_active(og, ot);
                    l.focused = og;
                }
                None => l.close_inner(dt, false),
            }
        })
    }

    /// Closes the details tab without remembering it.
    pub fn close_details(&mut self) -> Effects {
        self.track(|l| {
            if let Some((_, t)) = l.details_tab() {
                l.close_inner(t, false);
            }
        })
    }

    /// The viewer tab (a picture, an album or a 3D model), if the layout has one: its group and tab.
    pub fn viewer_tab(&self) -> Option<(GroupId, TabId)> {
        self.groups.iter().find_map(|g| {
            g.tabs
                .iter()
                .find(|t| matches!(t.kind, TabKind::Viewer { .. }))
                .map(|t| (g.id, t.id))
        })
    }

    /// The tab a viewer tab goes back to, when it still exists.
    pub fn viewer_origin(&self) -> Option<(GroupId, TabId)> {
        let (_, t) = self.viewer_tab()?;
        let from = self.tab(t)?.1.from?;
        self.tab(from).map(|(g, t)| (g.id, t.id))
    }

    /// Opens the viewer on `attachment` of `message` as the window's one viewer tab. `title` and
    /// `icon` are what its tab shows (kept for the run). The tab opened from is the focused group's
    /// shown tab (a chat, or the details tab when a square was clicked there): it is pinned when it
    /// is a preview (the viewer's preview would replace it, and Back would find nothing), and the
    /// viewer is the PREVIEW right after it, shown, its group focused. A viewer tab elsewhere closes
    /// first (not remembered); when the shown tab IS the viewer, it changes what it shows, in place.
    pub fn open_viewer(
        &mut self,
        message: MessageId,
        attachment: AttachmentId,
        title: String,
        icon: String,
    ) -> Effects {
        self.track(|l| {
            let from = l
                .group(l.focused)
                .map(|g| g.active)
                .filter(|a| *a != TabId::NONE);
            let existing = l.viewer_tab();
            if let (Some((vg, vt)), Some(f)) = (existing, from)
                && vt == f
            {
                if let Some(tab) = l
                    .group_mut(vg)
                    .and_then(|gr| gr.tabs.iter_mut().find(|x| x.id == vt))
                {
                    if let TabKind::Viewer {
                        message: m,
                        attachment: a,
                        ..
                    } = &mut tab.kind
                    {
                        *m = message;
                        *a = attachment;
                    }
                    tab.title = title;
                    tab.icon = icon;
                }
                l.focused = vg;
                return;
            }
            let conv = from
                .and_then(|f| l.tab(f))
                .and_then(|(_, t)| t.kind.chat().or(t.origin))
                .unwrap_or(ConversationId(0));
            if let Some((_, old)) = existing {
                l.close_inner(old, false);
            }
            let from = from.filter(|f| l.tab(*f).is_some());
            let g = from.and_then(|f| l.tab(f)).map_or(l.focused, |(g, _)| g.id);
            if let Some(f) = from {
                l.pin_tab_quiet(f);
            }
            let mut tab = l.new_tab(
                TabKind::Viewer {
                    conv,
                    message,
                    attachment,
                },
                true,
            );
            tab.title = title;
            tab.icon = icon;
            tab.from = from;
            let other_preview = l
                .group(g)
                .and_then(|gr| gr.tabs.iter().find(|t| t.preview).map(|t| t.id));
            if let Some(p) = other_preview {
                l.close_inner(p, false);
            }
            let after = from.and_then(|f| {
                l.group(g)
                    .and_then(|gr| gr.tabs.iter().position(|t| t.id == f))
                    .map(|i| i + 1)
            });
            l.insert_tab(g, tab, after);
            l.focused = g;
        })
    }

    /// Back (and Escape) in the viewer tab: the origin tab is shown and the viewer closes when it is a
    /// preview (a pinned one stays as a tab); with no origin tab the viewer closes. Nothing is
    /// remembered for reopening.
    pub fn viewer_back(&mut self) -> Effects {
        self.track(|l| {
            let Some((_, vt)) = l.viewer_tab() else {
                return;
            };
            let preview = l.tab(vt).is_some_and(|(_, t)| t.preview);
            match l.viewer_origin() {
                Some((og, ot)) => {
                    if preview {
                        l.close_inner(vt, false);
                    }
                    l.set_active(og, ot);
                    l.focused = og;
                }
                None => l.close_inner(vt, false),
            }
        })
    }

    /// Closes the viewer tab without remembering it.
    pub fn close_viewer(&mut self) -> Effects {
        self.track(|l| {
            if let Some((_, t)) = l.viewer_tab() {
                l.close_inner(t, false);
            }
        })
    }

    /// The Search tab (the message search results), if the layout has one: its group and tab.
    pub fn search_tab(&self) -> Option<(GroupId, TabId)> {
        self.find_kind(&TabKind::Search)
    }

    /// Opens the window's one Search tab as a PINNED tab after the focused group's active tab (an explicit
    /// choice: a list click's preview must not replace it). When the layout has the tab it is shown and its group
    /// focused, wherever it stands (and pinned); `query` is what the title carries.
    pub fn open_search(&mut self, query: &str) -> Effects {
        let fx = self.open(TabKind::Search, How::Pinned, At::Focused);
        self.set_search_query(query);
        fx
    }

    /// The query the Search tab's title shows after a colon (trimmed; empty: the title is "Search"). Kept for the
    /// run in the tab's `title`; nothing when the layout has no Search tab.
    pub fn set_search_query(&mut self, query: &str) {
        let query = query.trim();
        let Some((g, t)) = self.search_tab() else {
            return;
        };
        if let Some(tab) = self
            .group_mut(g)
            .and_then(|gr| gr.tabs.iter_mut().find(|x| x.id == t))
            && tab.title != query
        {
            tab.title = query.to_owned();
        }
    }

    /// Closes the Search tab without remembering it (a search is never reopened from the closed list).
    pub fn close_search(&mut self) -> Effects {
        self.track(|l| {
            if let Some((_, t)) = l.search_tab() {
                l.close_inner(t, false);
            }
        })
    }

    fn pin_tab_quiet(&mut self, tab: TabId) {
        if let Some(t) = self
            .groups
            .iter_mut()
            .flat_map(|g| g.tabs.iter_mut())
            .find(|t| t.id == tab)
        {
            t.preview = false;
        }
    }

    /// Pins a preview tab (typing, sending, a double click, a drag).
    pub fn pin(&mut self, tab: TabId) -> Effects {
        self.track(|l| {
            if let Some(t) = l
                .groups
                .iter_mut()
                .flat_map(|g| g.tabs.iter_mut())
                .find(|t| t.id == tab)
            {
                t.preview = false;
            }
        })
    }

    /// Whether `conv` stands in a preview tab (the cheap look before a pin).
    pub fn is_preview_chat(&self, conv: ConversationId) -> bool {
        self.groups
            .iter()
            .flat_map(|g| g.tabs.iter())
            .any(|t| t.preview && t.kind.chat() == Some(conv))
    }

    /// Pins the preview tab of chat `conv` (an edit of its composer: typing, sending, a reply, an
    /// edit of a message). Other tabs stay as they are.
    pub fn pin_chat(&mut self, conv: ConversationId) -> Effects {
        let tab = self
            .groups
            .iter()
            .flat_map(|g| g.tabs.iter())
            .find(|t| t.preview && t.kind.chat() == Some(conv))
            .map(|t| t.id);
        match tab {
            Some(t) => self.pin(t),
            None => Effects::default(),
        }
    }

    /// Shows a tab in its group, makes it the most recent and focuses the group.
    pub fn activate(&mut self, tab: TabId) -> Effects {
        self.track(|l| {
            if let Some((g, _)) = l.tab(tab).map(|(g, t)| (g.id, t.id)) {
                l.set_active(g, tab);
                l.focused = g;
            }
        })
    }

    /// Closes a tab and remembers it for `reopen_closed`. The next active tab is the most
    /// recently used; a group whose last tab closes goes (its share to the previous neighbour,
    /// else the next); the last group stays, empty.
    pub fn close(&mut self, tab: TabId) -> Effects {
        self.track(|l| l.close_inner(tab, true))
    }

    /// Moves a tab into `to` at `index`, showing it there and focusing the group; the source
    /// group goes when emptied. A preview stays a preview unless `pin` (a drag) or the target
    /// already has a preview (then the moved tab is pinned: no tab is lost).
    pub fn move_tab(&mut self, tab: TabId, to: GroupId, index: usize, pin: bool) -> Effects {
        self.track(|l| {
            if l.group(to).is_none() {
                return;
            }
            let Some((from, _, mut t)) = l.take_tab(tab) else {
                return;
            };
            if pin {
                t.preview = false;
            }
            if t.preview
                && from != to
                && l.group(to)
                    .is_some_and(|g| g.tabs.iter().any(|x| x.preview))
            {
                t.preview = false;
            }
            l.insert_tab(to, t, Some(index));
            if from != to {
                l.drop_if_empty(from);
            }
            l.focused = to;
        })
    }

    /// Opens a chat into `group` before `index` of its tabs, pinned (a chat of the list dropped
    /// on a tab row, where the insertion mark showed). A chat that has a tab anywhere moves that
    /// tab there; a group that is gone opens it as `open` does.
    pub fn open_into(&mut self, kind: TabKind, group: GroupId, index: usize) -> Effects {
        if let Some((_, t)) = self.find_kind(&kind) {
            return self.move_tab(t, group, index, true);
        }
        let mut fx = self.open(kind.clone(), How::Pinned, At::Group(group));
        if let Some((g, t)) = self.find_kind(&kind).filter(|(g, _)| *g == group) {
            fx.extend(self.move_tab(t, g, index, true));
        }
        fx
    }

    /// Moves a tab into a new group at `edge` of `group` (a drag, so the tab is pinned). Refused at eight groups (unless the
    /// tab's group goes with it) and for the only tab of `group` onto its own edge.
    pub fn split(&mut self, tab: TabId, group: GroupId, edge: Edge4) -> Effects {
        self.track(|l| {
            let Some(from) = l.tab(tab).map(|(g, _)| g.id) else {
                return;
            };
            if l.group(group).is_none() {
                return;
            }
            let only = l.group(from).is_some_and(|g| g.tabs.len() == 1);
            if (from == group && only) || !(only || l.can_add_group()) {
                return;
            }
            let Some((from, _, mut t)) = l.take_tab(tab) else {
                return;
            };
            // A drag onto an edge keeps the tab as a normal one.
            t.preview = false;
            l.drop_if_empty(from);
            // It fits (checked above, or `from` just went) and `group` is a leaf of the grid.
            let ng = l.add_group_at(group, edge);
            debug_assert!(ng.is_some(), "the split's new group was refused");
            if let Some(ng) = ng {
                l.insert_tab(ng, t, None);
                l.focused = ng;
            }
        })
    }

    /// Focuses a group.
    pub fn focus(&mut self, group: GroupId) -> Effects {
        self.track(|l| {
            if l.group(group).is_some() {
                l.focused = group;
            }
        })
    }

    /// Exchanges the places of two groups in the grid. The groups keep their tabs, active tab,
    /// mru and slot (so no pane changes and the effects are empty); the shares stay with the
    /// places, so each group takes the size of the place it moves to.
    pub fn swap(&mut self, a: GroupId, b: GroupId) -> Effects {
        self.track(|l| {
            if a != b && l.group(a).is_some() && l.group(b).is_some() {
                l.root.swap_leaves(a, b);
            }
        })
    }

    /// Shows another tab of the group: `Mru` forward is the previously used one, backward the
    /// least recently used; `Position` the next or previous in the tab row, wrapping. Focuses the
    /// group.
    pub fn cycle(&mut self, group: GroupId, order: Order, forward: bool) -> Effects {
        self.track(|l| {
            let Some(g) = l.group(group) else {
                return;
            };
            if g.tabs.len() < 2 {
                return;
            }
            let target = match order {
                Order::Mru => {
                    if forward {
                        g.mru[1]
                    } else {
                        g.mru[g.mru.len() - 1]
                    }
                }
                Order::Position => {
                    let n = g.tabs.len();
                    let i = g.tabs.iter().position(|t| t.id == g.active).unwrap_or(0);
                    g.tabs[if forward {
                        (i + 1) % n
                    } else {
                        (i + n - 1) % n
                    }]
                    .id
                }
            };
            l.set_active(group, target);
            l.focused = group;
        })
    }

    /// Brings back the most recently closed tab that can come back: into its old group at its
    /// old index when the group still exists, else into the focused group. Entries whose kind
    /// already has a tab are skipped (and forgotten).
    pub fn reopen_closed(&mut self) -> Effects {
        self.track(|l| {
            while let Some(c) = l.closed.pop() {
                if l.find_kind(&c.kind).is_some() {
                    continue;
                }
                let g = if l.group(c.group).is_some() {
                    c.group
                } else {
                    l.focused
                };
                let tab = l.new_tab(c.kind, false);
                l.insert_tab(g, tab, Some(c.index));
                l.focused = g;
                break;
            }
        })
    }

    /// A chat that went: its tab closes, and so do its group page and viewer tabs. It is not
    /// remembered for reopening. (A person's page names no chat: see [`Layout::forget_person`].)
    pub fn forget(&mut self, conv: ConversationId) -> Effects {
        self.track(|l| {
            let ids: Vec<TabId> = l
                .groups
                .iter()
                .flat_map(|g| g.tabs.iter())
                .filter(|t| match &t.kind {
                    TabKind::Chat(c) | TabKind::GroupPage(c) => *c == conv,
                    TabKind::Viewer { conv: c, .. } => *c == conv,
                    _ => false,
                })
                .map(|t| t.id)
                .collect();
            for id in ids {
                l.close_inner(id, false);
            }
            l.closed.retain(|c| match &c.kind {
                TabKind::Chat(x) | TabKind::GroupPage(x) => *x != conv,
                _ => true,
            });
        })
    }

    /// A person that went: their page tab closes.
    pub fn forget_person(&mut self, account: AccountId, user: &UserId) -> Effects {
        self.track(|l| {
            let ids: Vec<TabId> = l
                .groups
                .iter()
                .flat_map(|g| g.tabs.iter())
                .filter(|t| matches!(&t.kind, TabKind::Person { account: a, user: u } if *a == account && u == user))
                .map(|t| t.id)
                .collect();
            for id in ids {
                l.close_inner(id, false);
            }
        })
    }

    /// Two chats became one: the `from` chat's tab (and group page and viewer) now name `into`,
    /// or close when `into` already has one.
    pub fn merged(&mut self, from: ConversationId, into: ConversationId) -> Effects {
        self.track(|l| {
            let has_chat = l.find_kind(&TabKind::Chat(into)).is_some();
            let has_page = l.find_kind(&TabKind::GroupPage(into)).is_some();
            let mut gone = Vec::new();
            for t in l.groups.iter_mut().flat_map(|g| g.tabs.iter_mut()) {
                match &mut t.kind {
                    TabKind::Chat(c) if *c == from => {
                        if has_chat {
                            gone.push(t.id);
                        } else {
                            *c = into;
                        }
                    }
                    TabKind::GroupPage(c) if *c == from => {
                        if has_page {
                            gone.push(t.id);
                        } else {
                            *c = into;
                        }
                    }
                    TabKind::Viewer { conv, .. } if *conv == from => *conv = into,
                    _ => {}
                }
                if t.origin == Some(from) {
                    t.origin = Some(into);
                }
            }
            for id in gone {
                l.close_inner(id, false);
            }
            l.closed.retain(|c| match &c.kind {
                TabKind::Chat(x) | TabKind::GroupPage(x) => *x != from,
                _ => true,
            });
        })
    }

    /// Records where a hidden chat tab's timeline stood (the Qt layer calls it before the tab is
    /// hidden); the next `Show` of the tab carries it, once.
    pub fn set_place(&mut self, tab: TabId, place: Option<Place>) {
        if let Some(t) = self
            .groups
            .iter_mut()
            .flat_map(|g| g.tabs.iter_mut())
            .find(|t| t.id == tab)
        {
            t.place = place;
        }
    }

    /// Chooses the side area's view.
    pub fn set_side_view(&mut self, view: SideView) {
        self.side.view = view;
    }

    /// Shows or hides the side area.
    pub fn set_side_shown(&mut self, shown: bool) {
        self.side.shown = shown;
    }

    /// Moves the side area to an edge.
    pub fn set_side_edge(&mut self, at: Edge) {
        self.side.at = at;
    }

    /// Sets the side area's width in pixels (0 = the default); a bad value is ignored.
    pub fn set_side_width(&mut self, width: f64) {
        if width.is_finite() && width >= 0.0 {
            self.side.width = width;
        }
    }
}
