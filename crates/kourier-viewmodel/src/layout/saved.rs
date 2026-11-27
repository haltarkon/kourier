//! The saved form (preference `layout`) and the one-time read of the old two-pane prefs.
//!
//! JSON `{"v":1, "side", "root", "groups": [{"id","slot","tabs":[{"kind","preview"}],"active"}],
//! "focused"}`. No places, no viewer tabs, no search tabs, no closed list: they belong to the
//! run. `active` is an index into the group's saved tabs.
//!
//! Numbers are written so serde_json's default reader gives them back bit for bit (an arbitrary
//! share's 17 digits came back one ulp off, and the reader's `float_roundtrip` feature would
//! change float parsing for every crate of the workspace): a split's parts carry whole
//! millionths that sum to a million, the side width whole pixels.

use super::tree::fix_shares;
use super::{Axis, Group, GroupId, Layout, MAX_GROUPS, Node, SideArea, Tab, TabId, TabKind};
use kourier_model::ConversationId;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const VERSION: u64 = 1;

/// A split's parts in the saved form: whole millionths.
const MILLION: f64 = 1_000_000.0;

#[derive(Serialize, Deserialize)]
struct Saved {
    v: u64,
    side: SideArea,
    root: Option<SavedNode>,
    groups: Vec<SavedGroup>,
    focused: u32,
}

#[derive(Serialize, Deserialize)]
struct SavedGroup {
    id: u32,
    slot: u8,
    tabs: Vec<SavedTab>,
    active: usize,
}

#[derive(Serialize, Deserialize)]
struct SavedTab {
    kind: TabKind,
    preview: bool,
    /// The chat a details tab goes back to (kept only while that chat's tab is right before it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin: Option<ConversationId>,
}

/// The saved grid. A part's number is its weight: whole millionths summing to a million when
/// written, any positive numbers when read (scaled to shares that sum to 1; others make the
/// shares equal).
#[derive(Serialize, Deserialize)]
enum SavedNode {
    Leaf(u32),
    Split {
        axis: Axis,
        parts: Vec<(SavedNode, f64)>,
    },
}

fn saved_node(n: &Node) -> SavedNode {
    match n {
        Node::Leaf(g) => SavedNode::Leaf(g.0),
        Node::Split { axis, parts } => {
            let mut w: Vec<f64> = parts
                .iter()
                .map(|(_, s)| (s * MILLION).round().max(1.0))
                .collect();
            // Rounding misses the million by a few: the largest part takes the difference.
            let off = MILLION - w.iter().sum::<f64>();
            if let Some(big) = w.iter_mut().max_by(|a, b| a.total_cmp(b)) {
                *big += off;
            }
            SavedNode::Split {
                axis: *axis,
                parts: parts
                    .iter()
                    .zip(w)
                    .map(|((n, _), w)| (saved_node(n), w))
                    .collect(),
            }
        }
    }
}

/// The grid with the weights as shares; `prune` makes them sum to 1.
fn node_of(n: SavedNode) -> Node {
    match n {
        SavedNode::Leaf(g) => Node::Leaf(GroupId(g)),
        SavedNode::Split { axis, parts } => Node::Split {
            axis,
            parts: parts.into_iter().map(|(n, w)| (node_of(n), w)).collect(),
        },
    }
}

fn raw_of(l: &Layout) -> Saved {
    Saved {
        v: VERSION,
        side: SideArea {
            width: l.side.width.round(),
            ..l.side
        },
        root: Some(saved_node(&l.root)),
        groups: l
            .groups
            .iter()
            .map(|g| {
                let tabs: Vec<&Tab> = g.tabs.iter().collect();
                let active = tabs.iter().position(|t| t.id == g.active).unwrap_or(0);
                SavedGroup {
                    id: g.id.0,
                    slot: g.slot,
                    tabs: tabs
                        .iter()
                        .map(|t| SavedTab {
                            kind: t.kind.clone(),
                            preview: t.preview,
                            origin: t.origin,
                        })
                        .collect(),
                    active,
                }
            })
            .collect(),
        focused: l.focused.0,
    }
}

/// Keeps what is in the tree and in `ids`, each leaf once; drops parts that are gone.
fn prune(node: Node, ids: &HashSet<GroupId>, used: &mut HashSet<GroupId>) -> Option<Node> {
    match node {
        Node::Leaf(g) => (ids.contains(&g) && used.insert(g)).then_some(Node::Leaf(g)),
        Node::Split { axis, parts } => {
            let mut kept: Vec<(Node, f64)> = parts
                .into_iter()
                .filter_map(|(n, s)| prune(n, ids, used).map(|n| (n, s)))
                .collect();
            if kept.is_empty() {
                return None;
            }
            fix_shares(&mut kept);
            let mut n = Node::Split { axis, parts: kept };
            n.normalize();
            Some(n)
        }
    }
}

/// Builds a valid layout from saved data: drops tabs of chats that are not usable, tabs of a
/// kind already seen, viewer and search tabs, extra previews, then groups left empty; repairs
/// the tree, shares, slots and focus.
fn build(s: Saved, usable: &dyn Fn(ConversationId) -> bool) -> Layout {
    let mut side = s.side;
    if !side.width.is_finite() || side.width < 0.0 {
        side.width = 0.0;
    }
    let mut seen_groups = HashSet::new();
    let mut seen_kinds: Vec<TabKind> = Vec::new();
    // The window holds one details tab at most: the first one read stays.
    let mut details_seen = false;
    let mut next_tab = 1u32;
    let mut groups: Vec<Group> = Vec::new();
    let mut wanted_slots: Vec<Option<u8>> = Vec::new();
    for sg in s.groups {
        if groups.len() >= MAX_GROUPS {
            break;
        }
        if sg.id == 0 || !seen_groups.insert(sg.id) {
            continue;
        }
        let mut tabs = Vec::new();
        let mut active = None;
        let mut has_preview = false;
        for (i, st) in sg.tabs.into_iter().enumerate() {
            let usable_kind = match &st.kind {
                TabKind::Chat(c) | TabKind::GroupPage(c) => usable(*c),
                TabKind::Viewer { .. } | TabKind::Search => false,
                _ => true,
            };
            if !usable_kind
                || seen_kinds.iter().any(|k| k.same_slot_as(&st.kind))
                || (st.kind.is_details() && details_seen)
            {
                continue;
            }
            details_seen |= st.kind.is_details();
            seen_kinds.push(st.kind.clone());
            // The origin stands only when its chat's tab is right before the details tab.
            let origin = st.origin.filter(|o| {
                st.kind.is_details()
                    && tabs
                        .last()
                        .is_some_and(|t: &Tab| t.kind == TabKind::Chat(*o))
            });
            let preview = st.preview && !has_preview;
            has_preview |= preview;
            let id = TabId(next_tab);
            next_tab += 1;
            if i == sg.active {
                active = Some(id);
            }
            tabs.push(Tab {
                id,
                kind: st.kind,
                preview,
                place: None,
                origin,
                title: String::new(),
                icon: String::new(),
                from: None,
            });
        }
        if tabs.is_empty() {
            continue;
        }
        let active = active.unwrap_or(tabs[0].id);
        let mut mru = vec![active];
        mru.extend(tabs.iter().map(|t| t.id).filter(|t| *t != active));
        wanted_slots.push(Some(sg.slot).filter(|s| (*s as usize) < MAX_GROUPS));
        groups.push(Group {
            id: GroupId(sg.id),
            slot: 0,
            tabs,
            active,
            mru,
        });
    }
    if groups.is_empty() {
        return Layout::empty(side);
    }
    // Slots: a saved one that is valid and unused stays, the rest take the smallest free.
    let mut used_slots = HashSet::new();
    let mut given: Vec<Option<u8>> = Vec::new();
    for w in &wanted_slots {
        given.push(w.filter(|s| used_slots.insert(*s)));
    }
    for (g, w) in groups.iter_mut().zip(given) {
        g.slot = w.unwrap_or_else(|| {
            let s = (0..MAX_GROUPS as u8)
                .find(|s| !used_slots.contains(s))
                .expect("a free slot");
            used_slots.insert(s);
            s
        });
    }
    let ids: HashSet<GroupId> = groups.iter().map(|g| g.id).collect();
    let mut used = HashSet::new();
    let mut root = s.root.and_then(|r| prune(node_of(r), &ids, &mut used));
    let leftover: Vec<GroupId> = groups
        .iter()
        .map(|g| g.id)
        .filter(|g| !used.contains(g))
        .collect();
    if !leftover.is_empty() {
        let kept = used.len();
        let total = (kept + leftover.len()) as f64;
        let mut parts: Vec<(Node, f64)> = Vec::new();
        if let Some(r) = root.take() {
            parts.push((r, kept as f64 / total));
        }
        parts.extend(leftover.iter().map(|g| (Node::Leaf(*g), 1.0 / total)));
        let mut n = Node::Split {
            axis: Axis::Row,
            parts,
        };
        n.normalize();
        root = Some(n);
    }
    let root = root.expect("at least one group");
    let focused = if ids.contains(&GroupId(s.focused)) {
        GroupId(s.focused)
    } else {
        root.leaves()[0]
    };
    let next_group = groups.iter().map(|g| g.id.0).max().unwrap_or(0) + 1;
    Layout {
        root,
        groups,
        focused,
        side,
        closed: Vec::new(),
        next_group,
        next_tab,
    }
}

/// The old divider's share range: the same numbers as `kourier_app::prefs::SPLIT_WIDTH_MIN` and
/// `_MAX` (the saved-layout reader clamps to them).
pub const OLD_SPLIT_MIN: f64 = 0.25;
/// See [`OLD_SPLIT_MIN`].
pub const OLD_SPLIT_MAX: f64 = 0.75;

impl Layout {
    /// The saved form (JSON, version 1): side area, grid, tabs (kind and preview only), active
    /// tabs and the focused group. Viewer and search tabs are left out, and a group that held
    /// only those goes. Shares are kept to a millionth, the side width to a pixel; a saved form
    /// read back and saved again is the same text.
    pub fn to_saved(&self) -> String {
        let clean = build(raw_of(self), &|_| true);
        serde_json::to_string(&raw_of(&clean)).expect("plain data serialises")
    }

    /// Reads the saved form. A chat that is not `usable` loses its tab, a group left empty goes,
    /// the grid, shares, slots and focus are repaired. An unknown version or bad JSON gives
    /// `None`.
    pub fn from_saved(s: &str, usable: impl Fn(ConversationId) -> bool) -> Option<Layout> {
        let value: serde_json::Value = serde_json::from_str(s).ok()?;
        if value.get("v")?.as_u64()? != VERSION {
            return None;
        }
        let saved: Saved = serde_json::from_value(value).ok()?;
        Some(build(saved, &usable))
    }

    /// The old Split preferences, read once: `open_chat` and `split_chat` are chat ids (0 = none)
    /// and `split_width` is the first column's share. One group with the first usable chat, or
    /// two groups in a row (the first column's share clamped to 0.25..0.75), or the empty layout.
    pub fn from_old(
        open_chat: i64,
        split_chat: i64,
        split_width: f64,
        usable: impl Fn(ConversationId) -> bool,
    ) -> Layout {
        let mut chats: Vec<ConversationId> = Vec::new();
        for id in [open_chat, split_chat] {
            let c = ConversationId(id);
            if id > 0 && usable(c) && !chats.contains(&c) {
                chats.push(c);
            }
        }
        let side = Layout::default().side;
        let tab = |c: ConversationId| SavedTab {
            kind: TabKind::Chat(c),
            preview: false,
            origin: None,
        };
        let group = |n: u32, c: ConversationId| SavedGroup {
            id: n,
            slot: (n - 1) as u8,
            tabs: vec![tab(c)],
            active: 0,
        };
        let saved = match chats.as_slice() {
            [] => return Layout::empty(side),
            [a] => Saved {
                v: VERSION,
                side,
                root: Some(SavedNode::Leaf(1)),
                groups: vec![group(1, *a)],
                focused: 1,
            },
            [a, b, ..] => {
                let w = if split_width.is_finite() {
                    split_width.clamp(OLD_SPLIT_MIN, OLD_SPLIT_MAX)
                } else {
                    0.5
                };
                Saved {
                    v: VERSION,
                    side,
                    root: Some(SavedNode::Split {
                        axis: Axis::Row,
                        parts: vec![(SavedNode::Leaf(1), w), (SavedNode::Leaf(2), 1.0 - w)],
                    }),
                    groups: vec![group(1, *a), group(2, *b)],
                    focused: 1,
                }
            }
        };
        build(saved, &|_| true)
    }
}
