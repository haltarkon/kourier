//! The layout model of the workbench (`notes/kourier/flexible-layout.md`, design 1): a grid of
//! GROUPS as in VS Code's editor grid, each with its tabs, the side area, the closed-tab list,
//! the saved form and the geometry. Pure logic: no I/O, no Qt, no core calls.
//!
//! Words. A group is one rectangle of the grid (a tab row and the active tab's page). A tab is
//! one open thing in a group: a chat, a person's or a group's page, Settings, a viewer or the
//! message search results. A tab is pinned or the group's PREVIEW (at most one per group).
//!
//! Every operation is a `&mut self` method that returns [`Effects`]: the pane operations the Qt
//! layer carries out, in an order it can apply one by one (the drops, then the shows, then the
//! focus). The Qt layer keeps one timeline model per SLOT (0..=7); a group keeps its slot for
//! its whole life, so a tab that stays in its group never moves its timeline.
//!
//! Log safety (§9.1): ids only; nothing here is logged.

mod follow;
mod geometry;
mod ops;
mod saved;
mod tree;
mod view;

#[cfg(test)]
mod tests;

use kourier_model::{AccountId, AttachmentId, ConversationId, MessageId, UserId};
use serde::{Deserialize, Serialize};

pub use follow::{
    carry_out, drift, effects_of, follow_merge, follow_source, restored, shown_chats,
};
pub use geometry::{Divider, DividerId, Geometry, Mins, Rect};
pub use ops::{At, How, Order};
pub use saved::{OLD_SPLIT_MAX, OLD_SPLIT_MIN};
pub use tree::{Axis, Edge4, Node};
pub use view::{
    DetailsRow, DividerRow, GroupRow, PersonFacts, SearchRow, TabFacts, TabRow, View, ViewerRow,
    divider_id_text, kind_name, parse_divider_id, shown_slots, view_of, view_with_people,
};

/// The most groups a layout holds (Ctrl+1..8).
pub const MAX_GROUPS: usize = 8;
/// How many closed tabs [`Layout::reopen_closed`] remembers.
pub const CLOSED_KEPT: usize = 20;

/// Id of a group; never reused within one [`Layout`].
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GroupId(pub u32);

/// Id of a tab; never reused within one [`Layout`]. `TabId::NONE` is the `active` of an empty
/// group and no tab has it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TabId(pub u32);

impl TabId {
    /// The "no tab": the `active` of the empty sole group.
    pub const NONE: TabId = TabId(0);
}

/// What a tab shows.
#[derive(Clone, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum TabKind {
    /// A chat's timeline and composer. At most one tab per chat in the whole layout.
    Chat(ConversationId),
    /// A person's page. One tab per (account, user).
    Person {
        /// The account the person is seen from.
        account: AccountId,
        /// The person.
        user: UserId,
    },
    /// A group chat's page. One tab per conversation.
    GroupPage(ConversationId),
    /// Settings (once in the whole layout).
    Settings,
    /// The image viewer (once in the whole layout; a new open changes what it shows).
    Viewer {
        /// The chat of the message.
        conv: ConversationId,
        /// The message.
        message: MessageId,
        /// The attachment shown.
        attachment: AttachmentId,
    },
    /// The message search results (once in the whole layout).
    Search,
}

impl TabKind {
    /// The chat of a chat tab.
    pub fn chat(&self) -> Option<ConversationId> {
        match self {
            TabKind::Chat(c) => Some(*c),
            _ => None,
        }
    }

    /// Whether `self` and `other` are the same place for the one-tab rule: a chat, a person, a
    /// group page by their ids; Settings, Search and Viewer by kind alone.
    pub fn same_slot_as(&self, other: &TabKind) -> bool {
        match (self, other) {
            (TabKind::Viewer { .. }, TabKind::Viewer { .. }) => true,
            _ => self == other,
        }
    }

    /// Whether the kind is kept in the saved form and in the closed list (not a viewer, not the
    /// search results: they belong to the run).
    pub fn is_lasting(&self) -> bool {
        !matches!(self, TabKind::Viewer { .. } | TabKind::Search)
    }

    /// A person's or a group's page: the window holds at most ONE such tab (the "details tab").
    pub fn is_details(&self) -> bool {
        matches!(self, TabKind::Person { .. } | TabKind::GroupPage(_))
    }
}

/// Where a hidden chat tab's timeline stood, used once when the tab shows again.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    /// It followed the bottom.
    Newest,
    /// A message was at this offset from the top of the view.
    At {
        /// The anchor message.
        message: MessageId,
        /// Its offset in pixels.
        offset: f64,
    },
}

/// One open thing in a group.
#[derive(Clone, PartialEq, Debug)]
pub struct Tab {
    /// Its id.
    pub id: TabId,
    /// What it shows.
    pub kind: TabKind,
    /// The group's preview tab (italic title); pinned when false.
    pub preview: bool,
    /// Where its timeline stood when it was hidden (chat tabs).
    pub place: Option<Place>,
    /// The chat a details tab was opened from (its Back shows that chat's tab); `None` for any
    /// other tab and for a details tab with no origin (restored, or its chat tab closed).
    pub origin: Option<ConversationId>,
    /// A viewer tab's title ("Picture", "Album", a 3D model's file name) as QML handed it in with the open;
    /// kept for the run (the kind is never saved). Empty for every other tab.
    pub title: String,
    /// A viewer tab's icon name (empty for every other tab).
    pub icon: String,
    /// The tab a viewer tab was opened from (its Back shows that tab); `None` for any other tab and for a
    /// viewer whose origin tab is gone.
    pub from: Option<TabId>,
}

/// One rectangle of the grid.
#[derive(Clone, PartialEq, Debug)]
pub struct Group {
    /// Its id.
    pub id: GroupId,
    /// Its slot 0..=7, held for the group's whole life.
    pub slot: u8,
    /// Its tabs in tab-row order.
    pub tabs: Vec<Tab>,
    /// The shown tab (`TabId::NONE` in the empty sole group).
    pub active: TabId,
    /// Every tab of the group, most recently shown first (`mru[0]` is `active`).
    pub mru: Vec<TabId>,
}

impl Group {
    /// The tab with this id.
    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == id)
    }

    /// The shown tab.
    pub fn active_tab(&self) -> Option<&Tab> {
        self.tab(self.active)
    }

    /// The chat the group's pane shows: its active tab's chat.
    pub fn shown_chat(&self) -> Option<ConversationId> {
        self.active_tab().and_then(|t| t.kind.chat())
    }

    /// The chat whose PANE the group keeps: the shown chat, or, while a viewer tab opened from a chat
    /// tab of this group is the shown tab, that chat (not on screen, not read: `shown_chat` is `None`, but
    /// its rows stay, which is how the viewer follows its message: a download that finishes, a picture
    /// that is deleted).
    pub fn pane_chat(&self) -> Option<ConversationId> {
        let tab = self.active_tab()?;
        match &tab.kind {
            TabKind::Chat(c) => Some(*c),
            TabKind::Viewer { .. } => tab
                .from
                .and_then(|f| self.tab(f))
                .and_then(|f| f.kind.chat()),
            _ => None,
        }
    }
}

/// The views of the side area.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum SideView {
    /// The chat list.
    Chats,
    /// Archived chats.
    Archive,
    /// Search.
    Search,
    /// The accounts.
    Accounts,
}

/// The window edge the side area sits at.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Edge {
    /// Left.
    Left,
    /// Right.
    Right,
}

/// The side area: one view, switched by the strip at its outer edge.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct SideArea {
    /// The view shown.
    pub view: SideView,
    /// Whether the area is open.
    pub shown: bool,
    /// Its edge.
    pub at: Edge,
    /// Its width in pixels; 0 means "the default" (the Qt layer chooses it).
    pub width: f64,
}

/// A tab that was closed, for `reopen_closed`.
#[derive(Clone, PartialEq, Debug)]
pub struct ClosedTab {
    /// What it showed.
    pub kind: TabKind,
    /// The group it was in.
    pub group: GroupId,
    /// Its index in that group.
    pub index: usize,
}

/// One operation on the panes, for the Qt layer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum PaneOp {
    /// The slot's pane shows this chat (also when a group's active tab becomes a chat).
    Show {
        /// The slot.
        slot: u8,
        /// The chat.
        conv: ConversationId,
        /// Where its timeline starts.
        place: Place,
    },
    /// The slot shows no chat any more.
    Drop {
        /// The slot.
        slot: u8,
    },
    /// The pane in hand: the focused group's slot when its active tab is a chat, else none.
    Focus {
        /// The slot.
        slot: Option<u8>,
    },
}

/// The pane operations one layout operation caused, in the order to apply them.
pub type Effects = Vec<PaneOp>;

/// The whole layout.
///
/// The fields are public to read; change them only through the methods, which keep
/// [`Layout::check`] true.
#[derive(Clone, PartialEq, Debug)]
pub struct Layout {
    /// The grid.
    pub root: Node,
    /// The groups, in creation order.
    pub groups: Vec<Group>,
    /// The group in hand.
    pub focused: GroupId,
    /// The side area.
    pub side: SideArea,
    /// The last closed tabs, the newest last (at most [`CLOSED_KEPT`]).
    pub closed: Vec<ClosedTab>,
    pub(crate) next_group: u32,
    pub(crate) next_tab: u32,
}

impl Default for Layout {
    /// One empty group ("No chat open"), the side area shown at the left with Chats, width 0.
    fn default() -> Self {
        Layout::empty(SideArea {
            view: SideView::Chats,
            shown: true,
            at: Edge::Left,
            width: 0.0,
        })
    }
}

impl Layout {
    pub(crate) fn empty(side: SideArea) -> Layout {
        Layout {
            root: Node::Leaf(GroupId(1)),
            groups: vec![Group {
                id: GroupId(1),
                slot: 0,
                tabs: Vec::new(),
                active: TabId::NONE,
                mru: Vec::new(),
            }],
            focused: GroupId(1),
            side,
            closed: Vec::new(),
            next_group: 2,
            next_tab: 1,
        }
    }

    /// The group with this id.
    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    pub(crate) fn group_mut(&mut self, id: GroupId) -> Option<&mut Group> {
        self.groups.iter_mut().find(|g| g.id == id)
    }

    /// The group that holds a slot.
    pub fn group_in_slot(&self, slot: u8) -> Option<&Group> {
        self.groups.iter().find(|g| g.slot == slot)
    }

    /// The group in hand.
    pub fn focused_group(&self) -> &Group {
        self.group(self.focused).expect("checked: focused exists")
    }

    /// The tab with this id and the group that holds it.
    pub fn tab(&self, id: TabId) -> Option<(&Group, &Tab)> {
        self.groups.iter().find_map(|g| g.tab(id).map(|t| (g, t)))
    }

    /// The tab that already shows this kind (the one-tab rule), if any.
    pub fn find_kind(&self, kind: &TabKind) -> Option<(GroupId, TabId)> {
        self.groups.iter().find_map(|g| {
            g.tabs
                .iter()
                .find(|t| t.kind.same_slot_as(kind))
                .map(|t| (g.id, t.id))
        })
    }

    /// The groups in reading order (the tree's depth-first order).
    pub fn reading_order(&self) -> Vec<GroupId> {
        self.root.leaves()
    }

    /// How many groups stand side by side at most ([`Node::across`]): what the window's form
    /// (full, rail, narrow) asks for.
    pub fn across(&self) -> usize {
        self.root.across()
    }

    /// Whether a ninth group would be refused.
    pub fn can_add_group(&self) -> bool {
        self.groups.len() < MAX_GROUPS
    }

    /// The slot of the focused group when its pane holds a chat (the shown chat's, or the one a shown
    /// viewer tab came from).
    pub fn focus_slot(&self) -> Option<u8> {
        let g = self.focused_group();
        g.pane_chat().map(|_| g.slot)
    }

    /// Checks every invariant; `Err` names the first one broken.
    pub fn check(&self) -> Result<(), String> {
        use std::collections::HashSet;
        if self.groups.is_empty() || self.groups.len() > MAX_GROUPS {
            return Err(format!("{} groups", self.groups.len()));
        }
        if self.group(self.focused).is_none() {
            return Err("focused group does not exist".into());
        }
        if self.closed.len() > CLOSED_KEPT {
            return Err("closed list too long".into());
        }
        let mut slots = HashSet::new();
        let mut group_ids = HashSet::new();
        let mut tab_ids = HashSet::new();
        let mut kinds: Vec<&TabKind> = Vec::new();
        let mut details = 0;
        for g in &self.groups {
            if g.slot as usize >= MAX_GROUPS || !slots.insert(g.slot) {
                return Err(format!("slot {} bad or used twice", g.slot));
            }
            if g.id.0 == 0 || g.id.0 >= self.next_group || !group_ids.insert(g.id) {
                return Err(format!("group id {} bad", g.id.0));
            }
            if g.tabs.is_empty() {
                if self.groups.len() > 1 {
                    return Err(format!("group {} is empty", g.id.0));
                }
                if g.active != TabId::NONE || !g.mru.is_empty() {
                    return Err("empty group has an active tab".into());
                }
                continue;
            }
            if g.active == TabId::NONE || g.tab(g.active).is_none() {
                return Err(format!("group {}: active is not its tab", g.id.0));
            }
            if g.mru.len() != g.tabs.len()
                || g.mru.first() != Some(&g.active)
                || g.mru.iter().any(|m| g.tab(*m).is_none())
                || g.mru.iter().collect::<HashSet<_>>().len() != g.mru.len()
            {
                return Err(format!("group {}: mru is not its tabs", g.id.0));
            }
            if g.tabs.iter().filter(|t| t.preview).count() > 1 {
                return Err(format!("group {}: two previews", g.id.0));
            }
            for t in &g.tabs {
                if t.kind.is_details() {
                    details += 1;
                }
                if t.id == TabId::NONE || t.id.0 >= self.next_tab || !tab_ids.insert(t.id) {
                    return Err(format!("tab id {} bad", t.id.0));
                }
                if kinds.iter().any(|k| k.same_slot_as(&t.kind)) {
                    return Err(format!("tab {} is a second of its kind", t.id.0));
                }
                kinds.push(&t.kind);
            }
        }
        if details > 1 {
            return Err("two details tabs".into());
        }
        self.root.check()?;
        let mut leaves = self.root.leaves();
        if leaves.len() != self.groups.len() {
            return Err("tree and groups differ in count".into());
        }
        leaves.sort();
        leaves.dedup();
        if leaves.len() != self.groups.len() || leaves.iter().any(|l| !group_ids.contains(l)) {
            return Err("a group is not a leaf exactly once".into());
        }
        Ok(())
    }
}
