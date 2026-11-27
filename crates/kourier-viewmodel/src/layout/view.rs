//! The rows the Qt layer mirrors (L3b): the groups with their rectangles, the tabs of each
//! group and the dividers, built from a [`Layout`] and the facts the source holds about its
//! chats. Plain data with the diff's keys and changed roles, so the Qt models only apply.
//!
//! Log safety (§9.1): `Debug` of a row prints ids, kinds and flags only, never a title.

use std::collections::BTreeMap;

use kourier_model::{AccountId, ConversationId, UserId};

use super::{Axis, DividerId, GroupId, Layout, Mins, Rect, TabId, TabKind};
use crate::diff::RoleSet;
use crate::i18n::{trc, trfc};

/// What the source holds about a chat for its tab.
#[derive(Clone, PartialEq, Default)]
pub struct TabFacts {
    /// The chat's title.
    pub title: String,
    /// The avatar URL (empty: initials).
    pub avatar_url: String,
    /// The account's colour (`#rrggbb`).
    pub tint: String,
    /// Unread messages.
    pub unread: u32,
}

safe_debug!(TabFacts { unread });

/// The name of a tab kind as the models give it to QML.
pub fn kind_name(kind: &TabKind) -> &'static str {
    match kind {
        TabKind::Chat(_) => "chat",
        TabKind::Person { .. } => "person",
        TabKind::GroupPage(_) => "group",
        TabKind::Settings => "settings",
        TabKind::Viewer { .. } => "viewer",
        TabKind::Search => "search",
    }
}

/// One group of the grid.
#[derive(Clone, PartialEq)]
pub struct GroupRow {
    /// Its id (the diff key).
    pub group: GroupId,
    /// Its slot (the pool index of its page's models).
    pub slot: u8,
    /// Its rectangle in pixels.
    pub x: f64,
    /// See [`Self::x`].
    pub y: f64,
    /// See [`Self::x`].
    pub w: f64,
    /// See [`Self::x`].
    pub h: f64,
    /// It is the focused group.
    pub focused: bool,
    /// The kind of its active tab; empty for the empty group.
    pub active_kind: &'static str,
}

safe_debug!(GroupRow {
    group,
    slot,
    focused,
    active_kind
});

impl GroupRow {
    /// Which roles differ (the order of `GroupListModel`'s role names: groupId, slot, x, y,
    /// width, height, focused, kind).
    pub fn changed_roles(a: &GroupRow, b: &GroupRow) -> RoleSet {
        RoleSet::EMPTY
            .with_if(1, a.slot != b.slot)
            .with_if(2, a.x != b.x)
            .with_if(3, a.y != b.y)
            .with_if(4, a.w != b.w)
            .with_if(5, a.h != b.h)
            .with_if(6, a.focused != b.focused)
            .with_if(7, a.active_kind != b.active_kind)
    }
}

/// One tab of a group, in tab-row order.
#[derive(Clone, PartialEq)]
pub struct TabRow {
    /// Its id (the diff key).
    pub tab: TabId,
    /// The kind name ([`kind_name`]).
    pub kind: &'static str,
    /// The chat of a chat tab or of a group page, else 0.
    pub conv: i64,
    /// The title ("" for a chat the source does not hold).
    pub title: String,
    /// The avatar URL of a chat tab.
    pub avatar: String,
    /// The account's colour of a chat tab.
    pub tint: String,
    /// It is the group's preview tab (italic).
    pub preview: bool,
    /// It is the shown tab of its group.
    pub active: bool,
    /// Unread messages of a chat tab.
    pub unread: u32,
    /// The group the tab stands in.
    pub group: GroupId,
    /// It is the shown tab of the FOCUSED group (the one the narrow form's row marks).
    pub current: bool,
}

safe_debug!(TabRow {
    tab,
    kind,
    conv,
    preview,
    active,
    unread,
    group,
    current
});

impl TabRow {
    /// Which roles differ (tabId, kind, conversationId, title, avatar, tint, preview, active,
    /// unread, groupId, current).
    pub fn changed_roles(a: &TabRow, b: &TabRow) -> RoleSet {
        RoleSet::EMPTY
            .with_if(1, a.kind != b.kind)
            .with_if(2, a.conv != b.conv)
            .with_if(3, a.title != b.title)
            .with_if(4, a.avatar != b.avatar)
            .with_if(5, a.tint != b.tint)
            .with_if(6, a.preview != b.preview)
            .with_if(7, a.active != b.active)
            .with_if(8, a.unread != b.unread)
            .with_if(9, a.group != b.group)
            .with_if(10, a.current != b.current)
    }
}

/// One divider between two parts of a split.
#[derive(Clone, PartialEq)]
pub struct DividerRow {
    /// Its id as a string ([`divider_id_text`]; the diff key).
    pub id: String,
    /// "row" (a vertical line, dragged along x) or "column" (a horizontal line).
    pub axis: &'static str,
    /// Where the line starts.
    pub x: f64,
    /// See [`Self::x`].
    pub y: f64,
    /// The line's length.
    pub length: f64,
}

safe_debug!(DividerRow { id, axis });

impl DividerRow {
    /// Which roles differ (dividerId, axis, x, y, length).
    pub fn changed_roles(a: &DividerRow, b: &DividerRow) -> RoleSet {
        RoleSet::EMPTY
            .with_if(1, a.axis != b.axis)
            .with_if(2, a.x != b.x)
            .with_if(3, a.y != b.y)
            .with_if(4, a.length != b.length)
    }
}

/// A divider's id as text: its path of child indexes joined by `.`, a slash, the index before
/// it (the root split's first divider is `/0`).
pub fn divider_id_text(id: &DividerId) -> String {
    let path: Vec<String> = id.path.iter().map(u32::to_string).collect();
    format!("{}/{}", path.join("."), id.before)
}

/// The divider a text names ([`divider_id_text`]).
pub fn parse_divider_id(text: &str) -> Option<DividerId> {
    let (path, before) = text.split_once('/')?;
    let path = if path.is_empty() {
        Vec::new()
    } else {
        path.split('.')
            .map(|p| p.parse().ok())
            .collect::<Option<Vec<u32>>>()?
    };
    Some(DividerId {
        path,
        before: before.parse().ok()?,
    })
}

/// The details tab (a person's or a group's page), when the layout has one: what the window needs
/// to place its page and to ask for its subject again after a restart.
#[derive(Clone, PartialEq)]
pub struct DetailsRow {
    /// The group the tab stands in.
    pub group: GroupId,
    /// Its tab.
    pub tab: TabId,
    /// "person" or "group".
    pub kind: &'static str,
    /// The group page's chat, else 0.
    pub conv: i64,
    /// The person's account, else 0.
    pub account: i64,
    /// The person's id, else empty.
    pub user: String,
    /// The chat it was opened from (0: none).
    pub origin: i64,
    /// The chat tab right before it in its group (0: none): a restored page learns its origin from it.
    pub before_chat: i64,
    /// It is the shown tab of its group.
    pub shown: bool,
    /// It is the group's preview tab.
    pub preview: bool,
}

safe_debug!(DetailsRow {
    group,
    tab,
    kind,
    conv,
    origin,
    shown,
    preview
});

/// The viewer tab (a picture, an album or a 3D model), when the layout has one: what the window needs to
/// place the viewer's item.
#[derive(Clone, PartialEq)]
pub struct ViewerRow {
    /// The group the tab stands in.
    pub group: GroupId,
    /// Its tab.
    pub tab: TabId,
    /// It is the shown tab of its group.
    pub shown: bool,
    /// It is the group's preview tab.
    pub preview: bool,
    /// The tab it goes back to still exists.
    pub has_origin: bool,
}

safe_debug!(ViewerRow {
    group,
    tab,
    shown,
    preview,
    has_origin
});

/// The Search tab (the message search), when the layout has one: what the window needs to place its page.
#[derive(Clone, PartialEq)]
pub struct SearchRow {
    /// The group the tab stands in.
    pub group: GroupId,
    /// Its tab.
    pub tab: TabId,
    /// It is the shown tab of its group.
    pub shown: bool,
}

safe_debug!(SearchRow { group, tab, shown });

/// Every row of the layout.
#[derive(Clone, PartialEq, Debug)]
pub struct View {
    /// The Search tab, if any.
    pub search: Option<SearchRow>,
    /// The details tab, if any.
    pub details: Option<DetailsRow>,
    /// The viewer tab, if any.
    pub viewer: Option<ViewerRow>,
    /// The groups in reading order.
    pub groups: Vec<GroupRow>,
    /// The tabs of every group.
    pub tabs: BTreeMap<GroupId, Vec<TabRow>>,
    /// Every tab of every group: the groups in reading order, each group's tabs in its order
    /// (the narrow form's one row).
    pub all_tabs: Vec<TabRow>,
    /// How many groups stand side by side at most ([`Layout::across`]).
    pub across: usize,
    /// The dividers.
    pub dividers: Vec<DividerRow>,
}

/// What the source holds about a person for the tab of their page (the shown name, the picture).
pub type PersonFacts<'a> = &'a dyn Fn(AccountId, &UserId) -> Option<TabFacts>;

fn page_title(kind: &TabKind, facts: Option<&TabFacts>) -> String {
    match kind {
        TabKind::Chat(_) => facts.map(|f| f.title.clone()).unwrap_or_default(),
        TabKind::GroupPage(_) => facts.map_or_else(
            || trc("@title:tab", "Group").into_owned(),
            |f| f.title.clone(),
        ),
        TabKind::Person { .. } => facts.map_or_else(
            || trc("@title:tab", "Person").into_owned(),
            |f| f.title.clone(),
        ),
        TabKind::Settings => trc("@title:tab", "Settings").into_owned(),
        TabKind::Viewer { .. } => trc("@title:tab", "Picture").into_owned(),
        TabKind::Search => trc("@title:tab", "Search").into_owned(),
    }
}

/// The Search tab's title: "Search", and the query after a colon while it has one (plain text; the tab row's own
/// elision cuts a long one).
fn search_title(query: &str) -> String {
    if query.is_empty() {
        page_title(&TabKind::Search, None)
    } else {
        trfc(
            "@title:tab, %1 the text searched for",
            "Search: %1",
            &[query],
        )
    }
}

fn tab_row(
    tab: &super::Tab,
    group: GroupId,
    focused: bool,
    active: TabId,
    facts: &BTreeMap<ConversationId, TabFacts>,
    persons: PersonFacts,
) -> TabRow {
    let conv = match &tab.kind {
        TabKind::Chat(c) | TabKind::GroupPage(c) => Some(*c),
        _ => None,
    };
    let person = match &tab.kind {
        TabKind::Person { account, user } => persons(*account, user),
        _ => None,
    };
    let f = conv.and_then(|c| facts.get(&c)).or(person.as_ref());
    // (A chat's tab and a details tab show the subject's picture; the unread count is a chat's.)
    let chat = matches!(tab.kind, TabKind::Chat(_));
    let pictured = chat || tab.kind.is_details();
    TabRow {
        tab: tab.id,
        kind: kind_name(&tab.kind),
        conv: conv.map_or(0, |c| c.0),
        title: match &tab.kind {
            TabKind::Viewer { .. } if !tab.title.is_empty() => tab.title.clone(),
            TabKind::Search => search_title(&tab.title),
            kind => page_title(kind, f),
        },
        // (A viewer tab's avatar slot holds its icon name, the Search tab's is `search`.)
        avatar: if matches!(tab.kind, TabKind::Viewer { .. }) {
            tab.icon.clone()
        } else if matches!(tab.kind, TabKind::Search) {
            "search".to_owned()
        } else {
            f.filter(|_| pictured)
                .map(|f| f.avatar_url.clone())
                .unwrap_or_default()
        },
        tint: f
            .filter(|_| pictured)
            .map(|f| f.tint.clone())
            .unwrap_or_default(),
        preview: tab.preview,
        active: tab.id == active,
        unread: f.filter(|_| chat).map_or(0, |f| f.unread),
        group,
        current: focused && tab.id == active,
    }
}

/// The rows of `l` in `area`. `facts` answers for a list of chats (the source's own rows, one
/// entry per id, `None` for a chat it does not hold).
pub fn view_of(
    l: &Layout,
    area: Rect,
    mins: Mins,
    facts: &dyn Fn(&[ConversationId]) -> Vec<Option<TabFacts>>,
) -> View {
    view_with_people(l, area, mins, facts, &|_, _| None)
}

/// [`view_of`] with the facts of the people whose pages stand in tabs.
pub fn view_with_people(
    l: &Layout,
    area: Rect,
    mins: Mins,
    facts: &dyn Fn(&[ConversationId]) -> Vec<Option<TabFacts>>,
    persons: PersonFacts,
) -> View {
    let mut ids: Vec<ConversationId> = l
        .groups
        .iter()
        .flat_map(|g| g.tabs.iter())
        .filter_map(|t| match &t.kind {
            TabKind::Chat(c) | TabKind::GroupPage(c) => Some(*c),
            _ => None,
        })
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let known: BTreeMap<ConversationId, TabFacts> = ids
        .iter()
        .copied()
        .zip(facts(&ids))
        .filter_map(|(id, f)| f.map(|f| (id, f)))
        .collect();
    let geo = l.geometry(area, mins);
    let mut groups = Vec::new();
    let mut tabs = BTreeMap::new();
    let mut all_tabs = Vec::new();
    for gid in l.reading_order() {
        let Some(g) = l.group(gid) else { continue };
        let r = geo.rect_of(gid).unwrap_or(Rect {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        });
        groups.push(GroupRow {
            group: gid,
            slot: g.slot,
            x: r.x,
            y: r.y,
            w: r.w,
            h: r.h,
            focused: l.focused == gid,
            active_kind: g.active_tab().map_or("", |t| kind_name(&t.kind)),
        });
        let rows: Vec<TabRow> = g
            .tabs
            .iter()
            .map(|t| tab_row(t, gid, l.focused == gid, g.active, &known, persons))
            .collect();
        all_tabs.extend(rows.iter().cloned());
        tabs.insert(gid, rows);
    }
    let dividers = geo
        .dividers
        .iter()
        .map(|d| DividerRow {
            id: divider_id_text(&d.id),
            axis: match d.axis {
                Axis::Row => "row",
                Axis::Column => "column",
            },
            x: d.rect.x,
            y: d.rect.y,
            length: if d.axis == Axis::Row {
                d.rect.h
            } else {
                d.rect.w
            },
        })
        .collect();
    View {
        search: search_row(l),
        details: details_row(l),
        viewer: viewer_row(l),
        groups,
        tabs,
        all_tabs,
        across: l.across(),
        dividers,
    }
}

fn search_row(l: &Layout) -> Option<SearchRow> {
    let (gid, tid) = l.search_tab()?;
    let g = l.group(gid)?;
    Some(SearchRow {
        group: gid,
        tab: tid,
        shown: g.active == tid,
    })
}

fn viewer_row(l: &Layout) -> Option<ViewerRow> {
    let (gid, tid) = l.viewer_tab()?;
    let g = l.group(gid)?;
    let tab = g.tabs.iter().find(|t| t.id == tid)?;
    Some(ViewerRow {
        group: gid,
        tab: tid,
        shown: g.active == tid,
        preview: tab.preview,
        has_origin: l.viewer_origin().is_some(),
    })
}

fn details_row(l: &Layout) -> Option<DetailsRow> {
    let (gid, tid) = l.details_tab()?;
    let g = l.group(gid)?;
    let i = g.tabs.iter().position(|t| t.id == tid)?;
    let tab = &g.tabs[i];
    let (kind, conv, account, user) = match &tab.kind {
        TabKind::Person { account, user } => ("person", 0, account.0, user.as_str().to_owned()),
        TabKind::GroupPage(c) => ("group", c.0, 0, String::new()),
        _ => return None,
    };
    let before_chat = i
        .checked_sub(1)
        .and_then(|b| g.tabs[b].kind.chat())
        .map_or(0, |c| c.0);
    Some(DetailsRow {
        group: gid,
        tab: tid,
        kind,
        conv,
        account,
        user,
        origin: tab.origin.map_or(0, |c| c.0),
        before_chat,
        shown: g.active == tid,
        preview: tab.preview,
    })
}

/// The slots whose chat counts as on screen for the notification rule and the read marks:
/// every group whose active tab is a chat while the window shows them all (`all_visible`),
/// else only the focused group's. Sorted. ONE rule for the old two-pane calls and the new API.
pub fn shown_slots(l: &Layout, all_visible: bool) -> Vec<u8> {
    let mut slots: Vec<u8> = l
        .groups
        .iter()
        .filter(|g| g.shown_chat().is_some())
        .filter(|g| all_visible || g.id == l.focused)
        .map(|g| g.slot)
        .collect();
    slots.sort_unstable();
    slots
}

#[cfg(test)]
mod tests {
    use super::super::{At, Edge4, How};
    use super::*;
    use crate::diff::{ListOp, diff};

    const AREA: Rect = Rect {
        x: 0.0,
        y: 0.0,
        w: 1000.0,
        h: 600.0,
    };
    const MINS: Mins = Mins {
        group_w: 100.0,
        group_h: 100.0,
    };

    fn c(n: i64) -> ConversationId {
        ConversationId(n)
    }

    fn facts(
        names: &'static [(i64, &'static str, u32)],
    ) -> impl Fn(&[ConversationId]) -> Vec<Option<TabFacts>> {
        move |ids: &[ConversationId]| {
            ids.iter()
                .map(|id| {
                    names.iter().find(|n| n.0 == id.0).map(|n| TabFacts {
                        title: n.1.to_owned(),
                        avatar_url: String::new(),
                        tint: "#112233".into(),
                        unread: n.2,
                    })
                })
                .collect()
        }
    }

    const NAMES: &[(i64, &str, u32)] = &[(1, "One", 0), (2, "Two", 3), (3, "Three", 0)];
    const RENAMED: &[(i64, &str, u32)] = &[(1, "One", 0), (2, "Zwei", 3), (3, "Three", 0)];

    fn three() -> Layout {
        let mut l = Layout::default();
        l.open(TabKind::Chat(c(1)), How::Pinned, At::Focused);
        l.open(TabKind::Chat(c(2)), How::Pinned, At::Beside);
        l.open(TabKind::Chat(c(3)), How::Pinned, At::Beside);
        l.check().expect("valid");
        l
    }

    fn tab_diff(a: &View, b: &View, g: GroupId) -> Vec<ListOp> {
        diff(&a.tabs[&g], &b.tabs[&g], |t| t.tab, TabRow::changed_roles)
    }

    #[test]
    fn the_rows_follow_the_layout() {
        let l = three();
        let v = view_of(&l, AREA, MINS, &facts(NAMES));
        assert_eq!(v.groups.len(), 3);
        assert_eq!(v.dividers.len(), 2);
        assert_eq!(v.groups.iter().filter(|g| g.focused).count(), 1);
        assert!(v.groups.iter().all(|g| g.active_kind == "chat"));
        let titles: Vec<_> = v
            .groups
            .iter()
            .map(|g| v.tabs[&g.group][0].title.clone())
            .collect();
        assert_eq!(titles, ["One", "Two", "Three"]);
        assert_eq!(v.tabs[&v.groups[1].group][0].unread, 3);
        assert!(v.tabs.values().flatten().all(|t| t.active));
        // A chat the source does not hold has an empty title.
        let v = view_of(&l, AREA, MINS, &facts(&[]));
        assert!(v.tabs.values().flatten().all(|t| t.title.is_empty()));
    }

    #[test]
    fn all_tabs_hold_every_tab_in_reading_order_and_mark_the_focused_groups_shown_one() {
        let mut l = three();
        l.open(
            TabKind::Chat(c(4)),
            How::Pinned,
            At::Group(l.reading_order()[0]),
        );
        l.check().expect("valid");
        let v = view_of(&l, AREA, MINS, &facts(NAMES));
        let expected: Vec<TabId> = l
            .reading_order()
            .iter()
            .flat_map(|g| v.tabs[g].iter().map(|t| t.tab))
            .collect();
        let got: Vec<TabId> = v.all_tabs.iter().map(|t| t.tab).collect();
        assert_eq!(got, expected);
        assert_eq!(v.all_tabs.len(), 4);
        assert_eq!(v.across, 3);
        // `current` is the focused group's active tab, once.
        let current: Vec<_> = v.all_tabs.iter().filter(|t| t.current).collect();
        assert_eq!(current.len(), 1);
        assert_eq!(current[0].group, l.focused);
        assert_eq!(current[0].tab, l.focused_group().active);
        // Focusing another group moves the mark, as one changed role of two rows.
        let other = l.reading_order()[1];
        l.focus(other);
        let w = view_of(&l, AREA, MINS, &facts(NAMES));
        let ops = diff(&v.all_tabs, &w.all_tabs, |t| t.tab, TabRow::changed_roles);
        assert!(ops.iter().all(|o| matches!(o, ListOp::Change { .. })));
        assert_eq!(ops.len(), 2);
    }

    #[test]
    fn the_divider_id_round_trips() {
        let id = DividerId {
            path: vec![0, 2],
            before: 1,
        };
        assert_eq!(parse_divider_id(&divider_id_text(&id)), Some(id));
        let root = DividerId {
            path: vec![],
            before: 0,
        };
        assert_eq!(divider_id_text(&root), "/0");
        assert_eq!(parse_divider_id("/0"), Some(root));
        assert_eq!(parse_divider_id("x/0"), None);
        assert_eq!(parse_divider_id("nothing"), None);
    }

    #[test]
    fn a_renamed_chat_changes_one_tab_row_and_its_title_role() {
        let l = three();
        let a = view_of(&l, AREA, MINS, &facts(NAMES));
        let b = view_of(&l, AREA, MINS, &facts(RENAMED));
        let mut changed = 0;
        for g in &a.groups {
            let ops = tab_diff(&a, &b, g.group);
            changed += ops.len();
            for op in ops {
                assert_eq!(
                    op,
                    ListOp::Change {
                        at: 0,
                        roles: RoleSet::EMPTY.with(3)
                    }
                );
            }
        }
        assert_eq!(changed, 1);
        assert_eq!(a.groups, b.groups);
    }

    #[test]
    fn a_tab_moved_between_groups_is_a_remove_and_an_insert() {
        let mut l = three();
        let a = view_of(&l, AREA, MINS, &facts(NAMES));
        let (from, tab) = {
            let g = &l.groups[2];
            (g.id, g.tabs[0].id)
        };
        let to = l.groups[0].id;
        l.move_tab(tab, to, 1, true);
        l.check().expect("valid");
        let b = view_of(&l, AREA, MINS, &facts(NAMES));
        // (the old active tab stops being the shown one; the moved tab is shown)
        assert_eq!(
            tab_diff(&a, &b, to),
            [
                ListOp::Change {
                    at: 0,
                    roles: RoleSet::EMPTY.with(7)
                },
                ListOp::Insert { at: 1, n: 1 }
            ]
        );
        assert!(
            !b.tabs.contains_key(&from),
            "its group went with its last tab"
        );
        let ops = diff(&a.groups, &b.groups, |g| g.group, GroupRow::changed_roles);
        assert!(ops.contains(&ListOp::Remove { at: 2, n: 1 }));
    }

    #[test]
    fn a_resize_changes_only_geometry_fields() {
        let mut l = three();
        let a = view_of(&l, AREA, MINS, &facts(NAMES));
        let div = parse_divider_id(&a.dividers[0].id).expect("id");
        l.resize(&div, 0.3);
        let b = view_of(&l, AREA, MINS, &facts(NAMES));
        assert_eq!(a.tabs, b.tabs);
        let ops = diff(&a.groups, &b.groups, |g| g.group, GroupRow::changed_roles);
        assert!(!ops.is_empty());
        for op in ops {
            let ListOp::Change { roles, .. } = op else {
                panic!("only changes");
            };
            assert!(
                roles.iter().all(|r| (2..=5).contains(&r)),
                "x, y, width, height only"
            );
        }
        let ops = diff(
            &a.dividers,
            &b.dividers,
            |d| d.id.clone(),
            DividerRow::changed_roles,
        );
        assert!(ops.iter().all(|op| matches!(op, ListOp::Change { .. })));
    }

    #[test]
    fn the_shown_slots_are_the_chat_groups_or_the_focused_one() {
        let mut l = three();
        let all: Vec<u8> = l.groups.iter().map(|g| g.slot).collect();
        assert_eq!(shown_slots(&l, true), all);
        let one = l.focused_group().slot;
        assert_eq!(shown_slots(&l, false), [one]);
        // A group whose active tab is Settings shows no chat.
        l.open(TabKind::Settings, How::Pinned, At::Focused);
        assert!(!shown_slots(&l, true).contains(&one));
        assert!(shown_slots(&l, false).is_empty());
        let _ = Edge4::Left;
    }

    #[test]
    fn the_search_tab_is_titled_with_its_query_and_shows_the_search_icon() {
        let mut l = three();
        let _ = l.open_search("");
        let v = view_of(&l, AREA, MINS, &facts(NAMES));
        let row = v.search.clone().expect("the search row");
        assert!(row.shown);
        let t = v
            .tabs
            .values()
            .flatten()
            .find(|t| t.kind == "search")
            .expect("tab")
            .clone();
        assert_eq!(t.title, "Search");
        assert_eq!(t.avatar, "search");
        l.set_search_query("garden");
        let w = view_of(&l, AREA, MINS, &facts(NAMES));
        let t = w
            .tabs
            .values()
            .flatten()
            .find(|t| t.kind == "search")
            .expect("tab");
        assert_eq!(t.title, "Search: garden");
        // Only the title role changed.
        let g = row.group;
        let ops = tab_diff(&v, &w, g);
        assert_eq!(ops.len(), 1);
        assert!(
            matches!(&ops[0], ListOp::Change { roles, .. } if *roles == RoleSet::EMPTY.with(3))
        );
        let _ = l.close_search();
        assert!(view_of(&l, AREA, MINS, &facts(NAMES)).search.is_none());
    }
}
