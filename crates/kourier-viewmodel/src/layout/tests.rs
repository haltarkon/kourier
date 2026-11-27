use super::*;
use proptest::prelude::*;

fn c(n: i64) -> ConversationId {
    ConversationId(n)
}

fn chat(n: i64) -> TabKind {
    TabKind::Chat(c(n))
}

fn person(n: u8) -> TabKind {
    TabKind::Person {
        account: AccountId(1),
        user: UserId::parse(&format!("aci:u{n}")).expect("valid id"),
    }
}

fn viewer(conv: i64, m: i64) -> TabKind {
    TabKind::Viewer {
        conv: c(conv),
        message: MessageId(m),
        attachment: AttachmentId(1),
    }
}

const MINS: Mins = Mins {
    group_w: 100.0,
    group_h: 80.0,
};

fn area(w: f64, h: f64) -> Rect {
    Rect {
        x: 0.0,
        y: 0.0,
        w,
        h,
    }
}

fn pinned(l: &mut Layout, kind: TabKind, at: At) -> Effects {
    let fx = l.open(kind, How::Pinned, at);
    l.check().expect("valid");
    fx
}

fn preview(l: &mut Layout, kind: TabKind) -> Effects {
    let fx = l.open(kind, How::Preview, At::Focused);
    l.check().expect("valid");
    fx
}

fn tab_id(l: &Layout, kind: &TabKind) -> TabId {
    l.find_kind(kind).expect("tab exists").1
}

fn group_of(l: &Layout, kind: &TabKind) -> GroupId {
    l.find_kind(kind).expect("tab exists").0
}

fn kinds(l: &Layout, g: GroupId) -> Vec<TabKind> {
    l.group(g)
        .expect("group")
        .tabs
        .iter()
        .map(|t| t.kind.clone())
        .collect()
}

/// A row of `n` groups, chat `i + 1` in group `i`.
fn row(n: i64) -> Layout {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    for i in 2..=n {
        pinned(&mut l, chat(i), At::Beside);
    }
    l
}

/// The same grid, the shares equal to what the saved form keeps (millionths).
fn same_tree(a: &Node, b: &Node) -> bool {
    match (a, b) {
        (Node::Leaf(x), Node::Leaf(y)) => x == y,
        (
            Node::Split {
                axis: ax,
                parts: pa,
            },
            Node::Split {
                axis: bx,
                parts: pb,
            },
        ) => {
            ax == bx
                && pa.len() == pb.len()
                && pa
                    .iter()
                    .zip(pb)
                    .all(|((na, sa), (nb, sb))| (sa - sb).abs() < 1e-5 && same_tree(na, nb))
        }
        _ => false,
    }
}

fn shares(l: &Layout) -> Vec<f64> {
    match &l.root {
        Node::Split { parts, .. } => parts.iter().map(|(_, s)| *s).collect(),
        Node::Leaf(_) => vec![1.0],
    }
}

// ---- the default and open ----

#[test]
fn the_default_layout_is_one_empty_group_and_the_chats_side_area() {
    let l = Layout::default();
    l.check().expect("valid");
    assert_eq!(l.groups.len(), 1);
    assert!(l.groups[0].tabs.is_empty());
    assert_eq!(l.side.view, SideView::Chats);
    assert!(l.side.shown);
    assert_eq!(l.side.at, Edge::Left);
    assert_eq!(l.side.width, 0.0);
    assert_eq!(l.focus_slot(), None);
}

#[test]
fn a_preview_open_replaces_the_groups_preview_in_place() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    preview(&mut l, chat(2));
    pinned(&mut l, chat(3), At::Focused);
    let g = l.focused;
    assert_eq!(kinds(&l, g), vec![chat(1), chat(2), chat(3)]);
    l.activate(tab_id(&l, &chat(2)));
    let old = tab_id(&l, &chat(2));
    preview(&mut l, chat(4));
    assert_eq!(kinds(&l, g), vec![chat(1), chat(4), chat(3)]);
    assert!(l.find_kind(&chat(2)).is_none());
    assert_ne!(tab_id(&l, &chat(4)), old, "ids are not reused");
}

#[test]
fn a_preview_open_without_a_preview_goes_after_the_active_tab() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, chat(2), At::Focused);
    pinned(&mut l, chat(3), At::Focused);
    l.activate(tab_id(&l, &chat(1)));
    preview(&mut l, chat(4));
    assert_eq!(
        kinds(&l, l.focused),
        vec![chat(1), chat(4), chat(2), chat(3)]
    );
    assert!(l.tab(tab_id(&l, &chat(4))).expect("tab").1.preview);
}

#[test]
fn opening_a_chat_that_has_a_tab_reveals_it_and_ignores_where() {
    let mut l = row(2);
    let (g1, g2) = (group_of(&l, &chat(1)), group_of(&l, &chat(2)));
    l.focus(g2);
    let fx = pinned(&mut l, chat(1), At::Edge(g2, Edge4::Bottom));
    assert_eq!(l.groups.len(), 2);
    assert_eq!(l.focused, g1);
    assert_eq!(l.groups.iter().map(|g| g.tabs.len()).sum::<usize>(), 2);
    assert!(fx.contains(&PaneOp::Focus { slot: Some(0) }));
}

#[test]
fn a_pinned_open_of_the_previews_own_chat_pins_it() {
    let mut l = Layout::default();
    preview(&mut l, chat(1));
    assert!(l.focused_group().tabs[0].preview);
    pinned(&mut l, chat(1), At::Focused);
    assert!(!l.focused_group().tabs[0].preview);
    // An open as preview of a pinned chat leaves it pinned.
    preview(&mut l, chat(1));
    assert!(!l.focused_group().tabs[0].preview);
}

#[test]
fn an_open_of_the_viewer_changes_what_the_one_viewer_shows() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, viewer(1, 5), At::Focused);
    pinned(&mut l, viewer(1, 6), At::Beside);
    assert_eq!(l.groups.len(), 1);
    assert_eq!(kinds(&l, l.focused), vec![chat(1), viewer(1, 6)]);
}

#[test]
fn a_person_and_a_group_page_have_one_tab_each() {
    let mut l = Layout::default();
    // The window holds ONE person-or-group tab: a new one replaces the other, wherever it stands.
    pinned(&mut l, person(1), At::Focused);
    pinned(&mut l, person(2), At::Focused);
    assert_eq!(kinds(&l, l.focused), vec![person(2)]);
    pinned(&mut l, person(2), At::Beside);
    assert_eq!(
        l.groups.len(),
        1,
        "the same page is revealed, not opened again"
    );
    pinned(&mut l, TabKind::GroupPage(c(3)), At::Focused);
    pinned(&mut l, TabKind::GroupPage(c(3)), At::Beside);
    pinned(&mut l, TabKind::Settings, At::Focused);
    pinned(&mut l, TabKind::Settings, At::Beside);
    assert_eq!(l.groups.len(), 1);
    assert_eq!(
        kinds(&l, l.focused),
        vec![TabKind::GroupPage(c(3)), TabKind::Settings]
    );
}

#[test]
fn beside_uses_the_next_group_in_reading_order_else_splits_to_the_right() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, chat(2), At::Beside);
    assert_eq!(l.groups.len(), 2);
    assert_eq!(
        l.reading_order(),
        vec![group_of(&l, &chat(1)), group_of(&l, &chat(2))]
    );
    let g1 = group_of(&l, &chat(1));
    l.focus(g1);
    pinned(&mut l, chat(3), At::Beside);
    assert_eq!(l.groups.len(), 2, "went into the existing neighbour");
    assert_eq!(kinds(&l, group_of(&l, &chat(2))), vec![chat(2), chat(3)]);
    // From the last group it splits to the right of it.
    pinned(&mut l, chat(4), At::Beside);
    assert_eq!(l.groups.len(), 3);
    assert_eq!(l.reading_order().last(), Some(&group_of(&l, &chat(4))));
}

#[test]
fn an_edge_open_makes_a_group_at_that_edge_and_takes_half_the_share() {
    let mut l = row(2);
    let g2 = group_of(&l, &chat(2));
    pinned(&mut l, chat(3), At::Edge(g2, Edge4::Right));
    let s = shares(&l);
    assert_eq!(s.len(), 3, "a same-axis split is flattened");
    assert!(
        (s[0] - 0.5).abs() < 1e-12 && (s[1] - 0.25).abs() < 1e-12 && (s[2] - 0.25).abs() < 1e-12
    );
    pinned(&mut l, chat(4), At::Edge(g2, Edge4::Bottom));
    let Node::Split { parts, .. } = &l.root else {
        panic!("a split")
    };
    let Node::Split { axis, parts: inner } = &parts[1].0 else {
        panic!("the column")
    };
    assert_eq!(*axis, Axis::Column);
    assert_eq!(inner.len(), 2);
    assert!((parts[1].1 - 0.25).abs() < 1e-12);
    pinned(&mut l, chat(5), At::Edge(g2, Edge4::Left));
    l.check().expect("valid");
    assert_eq!(l.root.leaves().len(), 5);
}

#[test]
fn a_ninth_group_is_refused_and_changes_nothing() {
    let mut l = row(8);
    assert!(!l.can_add_group());
    let before = l.clone();
    let fx = l.open(chat(9), How::Pinned, At::Beside);
    assert!(fx.is_empty());
    assert_eq!(l, before);
    let g = l.focused;
    assert!(
        l.open(chat(9), How::Pinned, At::Edge(g, Edge4::Top))
            .is_empty()
    );
    assert_eq!(l, before);
    // A tab of a group with other tabs cannot split off either.
    pinned(&mut l, chat(10), At::Focused);
    let t = tab_id(&l, &chat(10));
    assert!(l.split(t, g, Edge4::Left).is_empty());
    assert_eq!(l.groups.len(), 8);
    // Opening into an existing group still works.
    assert!(
        !l.open(chat(11), How::Pinned, At::Group(g)).is_empty() || l.find_kind(&chat(11)).is_some()
    );
}

// ---- close, reopen ----

#[test]
fn close_shows_the_most_recently_used_tab_and_remembers_the_closed_one() {
    let mut l = Layout::default();
    for n in 1..=4 {
        pinned(&mut l, chat(n), At::Focused);
    }
    l.activate(tab_id(&l, &chat(2)));
    l.activate(tab_id(&l, &chat(4)));
    l.close(tab_id(&l, &chat(4)));
    assert_eq!(l.focused_group().active, tab_id(&l, &chat(2)));
    assert_eq!(l.closed.len(), 1);
    assert_eq!(l.closed[0].kind, chat(4));
    assert_eq!(l.closed[0].index, 3);
}

#[test]
fn closing_the_last_tab_of_a_group_removes_it_and_gives_the_share_to_the_previous_neighbour() {
    let mut l = row(3);
    l.resize(
        &DividerId {
            path: vec![],
            before: 0,
        },
        0.2,
    );
    let before = shares(&l);
    let t = tab_id(&l, &chat(2));
    l.close(t);
    l.check().expect("valid");
    let after = shares(&l);
    assert_eq!(after.len(), 2);
    assert!((after[0] - (before[0] + before[1])).abs() < 1e-12);
    assert!((after[1] - before[2]).abs() < 1e-12);
    // The first group's share goes to the next one.
    let t = tab_id(&l, &chat(1));
    l.close(t);
    assert_eq!(l.groups.len(), 1);
    assert!(matches!(l.root, Node::Leaf(_)));
}

#[test]
fn closing_the_only_tab_of_the_last_group_leaves_it_empty() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    let fx = l.close(tab_id(&l, &chat(1)));
    l.check().expect("valid");
    assert_eq!(l.groups.len(), 1);
    assert!(l.groups[0].tabs.is_empty());
    assert_eq!(l.groups[0].active, TabId::NONE);
    assert_eq!(
        fx,
        vec![PaneOp::Drop { slot: 0 }, PaneOp::Focus { slot: None }]
    );
}

#[test]
fn a_split_left_with_one_part_collapses_into_its_parent() {
    let mut l = row(2);
    let g2 = group_of(&l, &chat(2));
    pinned(&mut l, chat(3), At::Edge(g2, Edge4::Bottom));
    l.close(tab_id(&l, &chat(3)));
    l.check().expect("valid");
    let Node::Split { parts, .. } = &l.root else {
        panic!("a split")
    };
    assert!(parts.iter().all(|(n, _)| matches!(n, Node::Leaf(_))));
    assert_eq!(parts.len(), 2);
    assert!((parts[1].1 - 0.5).abs() < 1e-12);
}

#[test]
fn reopen_closed_puts_the_tab_back_at_its_index_in_its_group() {
    let mut l = Layout::default();
    for n in 1..=3 {
        pinned(&mut l, chat(n), At::Focused);
    }
    l.close(tab_id(&l, &chat(2)));
    let fx = l.reopen_closed();
    l.check().expect("valid");
    assert_eq!(kinds(&l, l.focused), vec![chat(1), chat(2), chat(3)]);
    assert_eq!(l.focused_group().active, tab_id(&l, &chat(2)));
    assert!(
        fx.iter()
            .any(|o| matches!(o, PaneOp::Show { conv, .. } if *conv == c(2)))
    );
}

#[test]
fn reopen_closed_goes_to_the_focused_group_when_its_group_is_gone_and_skips_chats_that_are_open() {
    let mut l = row(2);
    l.close(tab_id(&l, &chat(2)));
    l.close(tab_id(&l, &chat(1)));
    pinned(&mut l, chat(1), At::Focused);
    // The newest entry is chat 1 (open again), so it is skipped; chat 2 comes back.
    l.reopen_closed();
    l.check().expect("valid");
    assert_eq!(kinds(&l, l.focused), vec![chat(2), chat(1)]);
    assert!(l.closed.is_empty());
    assert!(l.reopen_closed().is_empty());
}

#[test]
fn the_closed_list_keeps_twenty_and_leaves_out_viewers_and_search() {
    let mut l = Layout::default();
    for n in 1..=25 {
        pinned(&mut l, chat(n), At::Focused);
        l.close(tab_id(&l, &chat(n)));
    }
    assert_eq!(l.closed.len(), CLOSED_KEPT);
    assert_eq!(l.closed[0].kind, chat(6));
    pinned(&mut l, viewer(1, 1), At::Focused);
    pinned(&mut l, TabKind::Search, At::Focused);
    l.close(tab_id(&l, &TabKind::Search));
    l.close(tab_id(&l, &viewer(1, 1)));
    assert_eq!(l.closed.len(), CLOSED_KEPT);
    assert_eq!(l.closed.last().expect("one").kind, chat(25));
}

// ---- move, split, swap, cycle ----

#[test]
fn move_tab_between_groups_shows_it_there_and_drops_an_emptied_source() {
    let mut l = row(3);
    let (g2, g3) = (group_of(&l, &chat(2)), group_of(&l, &chat(3)));
    let t = tab_id(&l, &chat(2));
    let fx = l.move_tab(t, g3, 0, true);
    l.check().expect("valid");
    assert!(l.group(g2).is_none());
    assert_eq!(kinds(&l, g3), vec![chat(2), chat(3)]);
    assert_eq!(l.focused, g3);
    assert_eq!(l.focused_group().active, t);
    assert!(fx.contains(&PaneOp::Drop { slot: 1 }));
    assert!(fx.contains(&PaneOp::Show {
        slot: 2,
        conv: c(2),
        place: Place::Newest
    }));
}

#[test]
fn move_tab_inside_a_group_reorders_it() {
    let mut l = Layout::default();
    for n in 1..=3 {
        pinned(&mut l, chat(n), At::Focused);
    }
    let g = l.focused;
    l.move_tab(tab_id(&l, &chat(3)), g, 0, false);
    l.check().expect("valid");
    assert_eq!(kinds(&l, g), vec![chat(3), chat(1), chat(2)]);
    l.move_tab(tab_id(&l, &chat(3)), g, 99, false);
    assert_eq!(kinds(&l, g), vec![chat(1), chat(2), chat(3)]);
}

#[test]
fn a_moved_preview_stays_a_preview_and_a_dragged_one_is_pinned() {
    let mut l = row(2);
    let g1 = group_of(&l, &chat(1));
    let g2 = group_of(&l, &chat(2));
    l.focus(g1);
    preview(&mut l, chat(7));
    let t = tab_id(&l, &chat(7));
    l.move_tab(t, g2, 0, false);
    assert!(l.tab(t).expect("tab").1.preview);
    l.move_tab(t, g1, 0, true);
    assert!(!l.tab(t).expect("tab").1.preview);
    l.check().expect("valid");
}

#[test]
fn a_moved_preview_into_a_group_with_a_preview_is_pinned_so_no_tab_is_lost() {
    let mut l = row(2);
    let g1 = group_of(&l, &chat(1));
    let g2 = group_of(&l, &chat(2));
    l.focus(g1);
    preview(&mut l, chat(7));
    l.focus(g2);
    preview(&mut l, chat(8));
    let t = tab_id(&l, &chat(7));
    l.move_tab(t, g2, 0, false);
    l.check().expect("valid");
    assert!(!l.tab(t).expect("tab").1.preview);
    assert!(l.tab(tab_id(&l, &chat(8))).expect("tab").1.preview);
}

#[test]
fn split_moves_the_tab_into_a_new_group_at_the_edge() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, chat(2), At::Focused);
    let g = l.focused;
    let fx = l.split(tab_id(&l, &chat(2)), g, Edge4::Bottom);
    l.check().expect("valid");
    assert_eq!(l.groups.len(), 2);
    let Node::Split { axis, .. } = &l.root else {
        panic!("a split")
    };
    assert_eq!(*axis, Axis::Column);
    assert_eq!(l.focused, group_of(&l, &chat(2)));
    assert!(fx.contains(&PaneOp::Show {
        slot: 1,
        conv: c(2),
        place: Place::Newest
    }));
}

#[test]
fn a_split_pins_the_preview_it_moves() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    preview(&mut l, chat(2));
    let g = l.focused;
    l.split(tab_id(&l, &chat(2)), g, Edge4::Right);
    l.check().expect("valid");
    assert!(!l.is_preview_chat(c(2)));
}

#[test]
fn open_into_puts_the_chat_at_the_place_and_moves_a_tab_it_has() {
    let mut l = row(1);
    let g = l.focused;
    pinned(&mut l, chat(2), At::Focused);
    pinned(&mut l, chat(3), At::Focused);
    l.activate(tab_id(&l, &chat(2)));
    // Before the first tab, although a new tab goes after the active one.
    let fx = l.open_into(chat(4), g, 0);
    l.check().expect("valid");
    assert_eq!(kinds(&l, g), vec![chat(4), chat(1), chat(2), chat(3)]);
    assert!(!l.is_preview_chat(c(4)));
    assert!(fx.contains(&PaneOp::Show {
        slot: l.focused_group().slot,
        conv: c(4),
        place: Place::Newest
    }));
    // A chat with a tab: that tab moves, no second one.
    l.open_into(chat(3), g, 1);
    assert_eq!(kinds(&l, g), vec![chat(4), chat(3), chat(1), chat(2)]);
    // A group that is gone: the focused one, where `open` puts it.
    l.open_into(chat(5), GroupId(99), 0);
    l.check().expect("valid");
    assert_eq!(group_of(&l, &chat(5)), g);
}

#[test]
fn splitting_a_groups_only_tab_onto_its_own_edge_is_refused() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    let g = l.focused;
    let before = l.clone();
    assert!(l.split(tab_id(&l, &chat(1)), g, Edge4::Right).is_empty());
    assert_eq!(l, before);
}

#[test]
fn splitting_the_only_tab_of_another_group_keeps_the_group_count_and_the_slot_pane() {
    let mut l = row(3);
    let g1 = group_of(&l, &chat(1));
    let fx = l.split(tab_id(&l, &chat(3)), g1, Edge4::Top);
    l.check().expect("valid");
    assert_eq!(l.groups.len(), 3);
    // Slot 2 was freed and taken again by the new group, so its pane did not change.
    assert!(
        fx.iter()
            .all(|o| !matches!(o, PaneOp::Show { slot: 2, .. } | PaneOp::Drop { slot: 2 }))
    );
}

#[test]
fn swap_exchanges_the_places_and_keeps_tabs_and_slots_with_their_groups() {
    let mut l = row(2);
    l.resize(
        &DividerId {
            path: vec![],
            before: 0,
        },
        0.3,
    );
    let (g1, g2) = (group_of(&l, &chat(1)), group_of(&l, &chat(2)));
    let fx = l.swap(g1, g2);
    l.check().expect("valid");
    assert!(fx.is_empty());
    assert_eq!(l.reading_order(), vec![g2, g1]);
    assert_eq!(l.group(g1).expect("g").slot, 0);
    assert_eq!(kinds(&l, g1), vec![chat(1)]);
    assert!(
        (shares(&l)[0] - 0.3).abs() < 1e-12,
        "the place keeps its size"
    );
}

#[test]
fn cycle_by_mru_and_by_position() {
    let mut l = Layout::default();
    for n in 1..=3 {
        pinned(&mut l, chat(n), At::Focused);
    }
    let g = l.focused;
    let t = |l: &Layout, n| tab_id(l, &chat(n));
    l.cycle(g, Order::Mru, true);
    assert_eq!(l.group(g).expect("g").active, t(&l, 2));
    l.cycle(g, Order::Mru, true);
    assert_eq!(l.group(g).expect("g").active, t(&l, 3));
    l.cycle(g, Order::Mru, false);
    assert_eq!(l.group(g).expect("g").active, t(&l, 1));
    l.activate(t(&l, 3));
    l.cycle(g, Order::Position, true);
    assert_eq!(l.group(g).expect("g").active, t(&l, 1));
    l.cycle(g, Order::Position, false);
    assert_eq!(l.group(g).expect("g").active, t(&l, 3));
    l.check().expect("valid");
}

#[test]
fn activate_focuses_the_tabs_group_and_shows_its_chat() {
    let mut l = row(2);
    let g1 = group_of(&l, &chat(1));
    assert_ne!(l.focused, g1);
    let fx = l.activate(tab_id(&l, &chat(1)));
    assert_eq!(l.focused, g1);
    assert_eq!(fx, vec![PaneOp::Focus { slot: Some(0) }]);
}

// ---- forget, merged, places, slots ----

#[test]
fn forget_closes_the_chat_and_its_group_page_and_viewer_tabs_and_is_not_reopened() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, chat(2), At::Focused);
    pinned(&mut l, TabKind::GroupPage(c(1)), At::Focused);
    pinned(&mut l, viewer(1, 9), At::Focused);
    l.close(tab_id(&l, &chat(2)));
    l.forget(c(1));
    l.check().expect("valid");
    assert!(l.groups[0].tabs.is_empty());
    assert_eq!(l.closed.len(), 1);
    // (The window holds one details tab: a person's page replaces a group's page.)
    pinned(&mut l, TabKind::GroupPage(c(3)), At::Focused);
    pinned(&mut l, person(1), At::Focused);
    assert_eq!(kinds(&l, l.focused), vec![person(1)]);
    l.forget_person(AccountId(1), &UserId::parse("aci:u1").expect("id"));
    assert!(l.groups[0].tabs.is_empty());
}

#[test]
fn merged_renames_the_chat_tab_or_closes_it_when_the_target_has_one() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, viewer(1, 2), At::Focused);
    l.merged(c(1), c(5));
    l.check().expect("valid");
    assert_eq!(kinds(&l, l.focused), vec![chat(5), viewer(5, 2)]);
    pinned(&mut l, chat(6), At::Focused);
    l.merged(c(6), c(5));
    l.check().expect("valid");
    assert_eq!(kinds(&l, l.focused), vec![chat(5), viewer(5, 2)]);
}

#[test]
fn a_set_place_comes_out_once_with_the_next_show() {
    let mut l = row(2);
    let t = tab_id(&l, &chat(1));
    let place = Place::At {
        message: MessageId(7),
        offset: 12.5,
    };
    l.set_place(t, Some(place));
    let g1 = group_of(&l, &chat(1));
    pinned(&mut l, person(1), At::Group(g1));
    let fx = l.activate(t);
    assert_eq!(
        fx,
        vec![
            PaneOp::Show {
                slot: 0,
                conv: c(1),
                place
            },
            PaneOp::Focus { slot: Some(0) }
        ]
    );
    pinned(&mut l, person(1), At::Group(g1));
    let fx = l.activate(t);
    assert!(fx.contains(&PaneOp::Show {
        slot: 0,
        conv: c(1),
        place: Place::Newest
    }));
}

#[test]
fn a_group_keeps_its_slot_and_a_new_group_takes_the_smallest_free_one() {
    let mut l = row(3);
    let slots = |l: &Layout| l.groups.iter().map(|g| g.slot).collect::<Vec<_>>();
    assert_eq!(slots(&l), vec![0, 1, 2]);
    l.close(tab_id(&l, &chat(1)));
    assert_eq!(slots(&l), vec![1, 2]);
    let g = l.focused;
    pinned(&mut l, chat(9), At::Edge(g, Edge4::Right));
    assert_eq!(l.group_in_slot(0).expect("slot 0").shown_chat(), Some(c(9)));
}

#[test]
fn effects_drop_before_show_and_focus_comes_last() {
    let mut l = row(2);
    let g1 = group_of(&l, &chat(1));
    l.focus(g1);
    // Settings replaces chat 1 as the active tab: slot 0 drops, focus has no slot.
    let fx = pinned(&mut l, TabKind::Settings, At::Focused);
    assert_eq!(
        fx,
        vec![PaneOp::Drop { slot: 0 }, PaneOp::Focus { slot: None }]
    );
    // Moving chat 2 over: drop of slot 1, show in slot 0 (replaces Settings), focus slot 0.
    let g1 = l.focused;
    let fx = l.move_tab(tab_id(&l, &chat(2)), g1, 0, true);
    assert_eq!(
        fx,
        vec![
            PaneOp::Drop { slot: 1 },
            PaneOp::Show {
                slot: 0,
                conv: c(2),
                place: Place::Newest
            },
            PaneOp::Focus { slot: Some(0) },
        ]
    );
}

#[test]
fn a_tab_moved_into_a_lower_slot_is_shown_there_after_its_group_shows_its_next_chat() {
    // Slot 0 shows chat 5, slot 1 chats 6 and 20 with 20 shown (the `tabs_win_ui` group-keys
    // state where Ctrl+Alt+Left lost the tab): chat 20 moves into slot 0. The source refuses a chat
    // another pane still shows, so slot 1 is shown chat 6 first.
    let mut l = Layout::default();
    pinned(&mut l, chat(5), At::Focused);
    let g1 = l.focused;
    pinned(&mut l, chat(6), At::Edge(g1, Edge4::Right));
    let g2 = l.focused;
    pinned(&mut l, chat(20), At::Focused);
    assert_eq!(kinds(&l, g2), vec![chat(6), chat(20)]);
    let fx = l.move_tab(tab_id(&l, &chat(20)), g1, 1, true);
    l.check().expect("valid");
    assert_eq!(kinds(&l, g1), vec![chat(5), chat(20)]);
    assert_eq!(
        fx,
        vec![
            PaneOp::Show {
                slot: 1,
                conv: c(6),
                place: Place::Newest
            },
            PaneOp::Show {
                slot: 0,
                conv: c(20),
                place: Place::Newest
            },
            PaneOp::Focus { slot: Some(0) },
        ]
    );
    let mut sim = Sim {
        shown: [Some(c(5)), Some(c(20)), None, None, None, None, None, None],
        focus: Some(1),
    };
    sim_apply(&mut sim, &fx);
    assert_eq!(sim, sim_expected(&l));
}

#[test]
fn pin_changes_no_pane() {
    let mut l = Layout::default();
    preview(&mut l, chat(1));
    let t = tab_id(&l, &chat(1));
    assert!(l.pin(t).is_empty());
    assert!(!l.tab(t).expect("tab").1.preview);
}

#[test]
fn pin_chat_pins_only_the_preview_of_that_chat() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    preview(&mut l, chat(2));
    assert!(l.is_preview_chat(c(2)));
    assert!(!l.is_preview_chat(c(1)));
    assert!(l.pin_chat(c(1)).is_empty());
    assert!(l.is_preview_chat(c(2)));
    assert!(l.pin_chat(c(2)).is_empty());
    assert!(!l.is_preview_chat(c(2)));
}

#[test]
fn side_area_setters_keep_what_is_valid() {
    let mut l = Layout::default();
    l.set_side_view(SideView::Archive);
    l.set_side_shown(false);
    l.set_side_edge(Edge::Right);
    l.set_side_width(300.0);
    l.set_side_width(f64::NAN);
    l.set_side_width(-4.0);
    assert_eq!(
        l.side,
        SideArea {
            view: SideView::Archive,
            shown: false,
            at: Edge::Right,
            width: 300.0
        }
    );
}

// ---- geometry ----

#[test]
fn geometry_tiles_the_area_with_dividers_on_the_shared_edges() {
    let l = row(3);
    let g = l.geometry(area(1001.0, 500.0), MINS);
    assert!(g.fits);
    assert_eq!(g.groups.len(), 3);
    assert_eq!(g.dividers.len(), 2);
    let r: Vec<Rect> = g.groups.iter().map(|(_, r)| *r).collect();
    assert_eq!(r[0].x, 0.0);
    assert_eq!(r[0].x + r[0].w, r[1].x);
    assert_eq!(r[1].x + r[1].w, r[2].x);
    assert_eq!(r[2].x + r[2].w, 1001.0);
    assert_eq!(g.dividers[0].rect.x, r[1].x);
    assert_eq!(g.dividers[0].rect.w, 0.0);
    assert_eq!(g.dividers[0].rect.h, 500.0);
    assert_eq!(g.dividers[0].axis, Axis::Row);
    assert!(r.iter().all(|r| r.x.fract() == 0.0 || r.x == 0.0));
}

#[test]
fn geometry_clamps_a_share_under_the_minimum_where_the_area_allows() {
    let mut l = row(2);
    l.resize(
        &DividerId {
            path: vec![],
            before: 0,
        },
        0.05,
    );
    let g = l.geometry(area(1000.0, 500.0), MINS);
    assert!(g.fits);
    assert_eq!(g.groups[0].1.w, 100.0);
    assert_eq!(g.groups[1].1.w, 900.0);
}

#[test]
fn geometry_says_it_does_not_fit_and_still_tiles() {
    let l = row(4);
    let g = l.geometry(area(300.0, 500.0), MINS);
    assert!(!g.fits);
    let total: f64 = g.groups.iter().map(|(_, r)| r.w).sum();
    assert_eq!(total, 300.0);
    let l = Layout::default();
    assert!(!l.geometry(area(50.0, 500.0), MINS).fits);
    assert!(l.geometry(area(500.0, 500.0), MINS).fits);
}

#[test]
fn geometry_of_a_column_inside_a_row_and_the_divider_ids() {
    let mut l = row(2);
    let g2 = group_of(&l, &chat(2));
    pinned(&mut l, chat(3), At::Edge(g2, Edge4::Bottom));
    let g = l.geometry(area(800.0, 600.0), MINS);
    assert_eq!(g.dividers.len(), 2);
    let ids: Vec<&DividerId> = g.dividers.iter().map(|d| &d.id).collect();
    assert!(ids.contains(&&DividerId {
        path: vec![],
        before: 0
    }));
    assert!(ids.contains(&&DividerId {
        path: vec![1],
        before: 0
    }));
    let col = g
        .dividers
        .iter()
        .find(|d| d.axis == Axis::Column)
        .expect("column divider");
    assert_eq!(col.rect.w, 400.0);
    assert_eq!(col.rect.h, 0.0);
    assert_eq!(col.rect.y, 300.0);
    assert_eq!(col.rect.x, 400.0);
}

#[test]
fn dragging_a_divider_follows_the_pointer_and_stops_at_the_minimums() {
    let mut l = row(3);
    let a = area(900.0, 400.0);
    let d = DividerId {
        path: vec![],
        before: 0,
    };
    l.drag_divider(&d, 200.0, a, MINS);
    let g = l.geometry(a, MINS);
    assert_eq!(g.groups[0].1.w, 200.0);
    assert!(
        (g.groups[1].1.w - 475.0).abs() <= 1.0,
        "the pair keeps its span: {g:?}"
    );
    assert_eq!(g.groups[2].1.w, 225.0, "the other parts keep their size");
    l.drag_divider(&d, 5.0, a, MINS);
    assert_eq!(l.geometry(a, MINS).groups[0].1.w, 100.0);
    l.drag_divider(&d, 5000.0, a, MINS);
    let g = l.geometry(a, MINS);
    assert_eq!(
        g.groups[0].1.w, 575.0,
        "the third group keeps its width; the second its minimum"
    );
    assert_eq!(g.groups[1].1.w, 100.0);
    l.check().expect("valid");
    // A divider that is not there changes nothing.
    let before = l.clone();
    l.drag_divider(
        &DividerId {
            path: vec![4],
            before: 0,
        },
        10.0,
        a,
        MINS,
    );
    l.resize(
        &DividerId {
            path: vec![],
            before: 9,
        },
        0.5,
    );
    assert_eq!(l, before);
}

// ---- saved form ----

#[test]
fn the_saved_form_round_trips_groups_tabs_tree_and_focus() {
    let mut l = row(3);
    let g2 = group_of(&l, &chat(2));
    pinned(&mut l, chat(4), At::Edge(g2, Edge4::Bottom));
    preview(&mut l, chat(5));
    pinned(&mut l, person(1), At::Focused);
    l.resize(
        &DividerId {
            path: vec![],
            before: 0,
        },
        0.3,
    );
    l.set_side_view(SideView::Accounts);
    l.set_side_width(280.0);
    let s = l.to_saved();
    assert!(s.starts_with("{\"v\":1"));
    let back = Layout::from_saved(&s, |_| true).expect("loads");
    back.check().expect("valid");
    assert!(same_tree(&back.root, &l.root));
    assert_eq!(back.side, l.side);
    assert_eq!(back.groups.len(), l.groups.len());
    for (a, b) in back.groups.iter().zip(&l.groups) {
        assert_eq!(a.slot, b.slot);
        assert_eq!(
            a.tabs
                .iter()
                .map(|t| (&t.kind, t.preview))
                .collect::<Vec<_>>(),
            b.tabs
                .iter()
                .map(|t| (&t.kind, t.preview))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            a.active_tab().map(|t| &t.kind),
            b.active_tab().map(|t| &t.kind)
        );
    }
    assert_eq!(back.focused, l.focused);
    assert_eq!(back.to_saved(), s);
}

#[test]
fn the_saved_form_leaves_out_places_viewers_and_search_and_the_group_that_held_only_them() {
    let mut l = row(2);
    let t = tab_id(&l, &chat(1));
    l.set_place(t, Some(Place::Newest));
    let g1 = group_of(&l, &chat(1));
    pinned(&mut l, viewer(1, 3), At::Group(g1));
    let g2 = group_of(&l, &chat(2));
    pinned(&mut l, TabKind::Search, At::Group(g2));
    l.close(tab_id(&l, &chat(2)));
    pinned(&mut l, TabKind::Search, At::Edge(g1, Edge4::Right));
    let s = l.to_saved();
    assert!(!s.contains("Viewer") && !s.contains("Search\"") && !s.contains("place"));
    let back = Layout::from_saved(&s, |_| true).expect("loads");
    back.check().expect("valid");
    assert_eq!(back.groups.len(), 1);
    assert_eq!(kinds(&back, back.focused), vec![chat(1)]);
}

#[test]
fn loading_drops_unusable_chats_then_empty_groups_and_repairs_the_shares() {
    let mut l = row(3);
    l.resize(
        &DividerId {
            path: vec![],
            before: 0,
        },
        0.2,
    );
    let s = l.to_saved();
    let back = Layout::from_saved(&s, |conv| conv != c(2)).expect("loads");
    back.check().expect("valid");
    assert_eq!(back.groups.len(), 2);
    let sh = shares(&back);
    assert!((sh.iter().sum::<f64>() - 1.0).abs() < 1e-12);
    assert!(back.find_kind(&chat(2)).is_none());
    let none = Layout::from_saved(&s, |_| false).expect("loads");
    none.check().expect("valid");
    assert!(none.groups[0].tabs.is_empty());
    assert_eq!(none.side, l.side);
}

#[test]
fn the_saved_form_writes_whole_millionths_and_a_whole_pixel_width() {
    // Thirds: 1/2, 1/4, 1/4, then 1/3, 5/12, 1/4, then 1/3, 1/3, 1/3.
    let mut l = row(3);
    let d = |before| DividerId {
        path: vec![],
        before,
    };
    l.resize(&d(0), 4.0 / 9.0);
    l.resize(&d(1), 0.5);
    l.set_side_width(283.4);
    let s = l.to_saved();
    // 333333 three times misses the million by one: the largest part takes it.
    assert_eq!(s.matches("333333.0").count(), 2, "{s}");
    assert_eq!(s.matches("333334.0").count(), 1, "{s}");
    assert!(s.contains("\"width\":283.0"), "{s}");
    let back = Layout::from_saved(&s, |_| true).expect("loads");
    back.check().expect("valid");
    assert_eq!(back.side.width, 283.0);
    assert!(same_tree(&back.root, &l.root));
    assert_eq!(back.to_saved(), s);
    // A hand-written form may carry any positive weights.
    let (head, rest) = s.split_at(s.find("\"root\":").expect("root"));
    let tail = &rest[rest.find(",\"groups\"").expect("groups")..];
    let hand = format!(
        "{head}\"root\":{{\"Split\":{{\"axis\":\"Row\",\"parts\":[[{{\"Leaf\":1}},1],[{{\"Leaf\":2}},1],[{{\"Leaf\":3}},2]]}}}}{tail}"
    );
    let back = Layout::from_saved(&hand, |_| true).expect("loads");
    back.check().expect("valid");
    assert_eq!(shares(&back), vec![0.25, 0.25, 0.5]);
}

#[test]
fn an_unknown_version_or_bad_json_gives_none() {
    assert!(Layout::from_saved("", |_| true).is_none());
    assert!(Layout::from_saved("[1]", |_| true).is_none());
    assert!(Layout::from_saved("{\"v\":2}", |_| true).is_none());
    assert!(Layout::from_saved("{\"v\":1}", |_| true).is_none());
    assert!(Layout::from_saved("{\"v\":1,\"side\":3}", |_| true).is_none());
}

#[test]
fn a_hand_damaged_saved_form_is_repaired() {
    // A duplicate chat, a missing group in the tree, a group not in the tree, bad shares,
    // two previews, an unknown focus.
    let s = r#"{"v":1,"side":{"view":"Chats","shown":true,"at":"Left","width":-5.0},
      "root":{"Split":{"axis":"Row","parts":[[{"Leaf":1},0.0],[{"Leaf":9},-3.0]]}},
      "groups":[
        {"id":1,"slot":3,"tabs":[{"kind":{"Chat":1},"preview":true},{"kind":{"Chat":2},"preview":true}],"active":7},
        {"id":2,"slot":3,"tabs":[{"kind":{"Chat":1},"preview":false}],"active":0},
        {"id":3,"slot":200,"tabs":[{"kind":"Settings","preview":false}],"active":0}],
      "focused":77}"#;
    let l = Layout::from_saved(s, |_| true).expect("loads");
    l.check().expect("valid");
    assert_eq!(l.groups.len(), 2, "group 2 held only a duplicate chat");
    assert_eq!(l.side.width, 0.0);
    assert_eq!(l.groups[0].tabs.iter().filter(|t| t.preview).count(), 1);
    assert_eq!(l.focused, l.root.leaves()[0]);
}

#[test]
fn the_old_prefs_make_one_group_two_groups_or_none() {
    let all = |_: ConversationId| true;
    let l = Layout::from_old(0, 0, 0.5, all);
    l.check().expect("valid");
    assert!(l.groups[0].tabs.is_empty());
    let l = Layout::from_old(4, 0, 0.5, all);
    l.check().expect("valid");
    assert_eq!(l.groups.len(), 1);
    assert_eq!(kinds(&l, l.focused), vec![chat(4)]);
    let l = Layout::from_old(4, 5, 0.35, all);
    l.check().expect("valid");
    assert_eq!(l.groups.len(), 2);
    assert!((shares(&l)[0] - 0.35).abs() < 1e-12);
    assert_eq!(l.focused, group_of(&l, &chat(4)));
    assert!(l.groups.iter().all(|g| !g.tabs[0].preview));
    // The width is clamped; the same chat twice is one group; unusable chats are skipped.
    assert!((shares(&Layout::from_old(4, 5, 0.9, all))[0] - 0.75).abs() < 1e-12);
    assert!((shares(&Layout::from_old(4, 5, 0.0, all))[0] - 0.25).abs() < 1e-12);
    assert!((shares(&Layout::from_old(4, 5, f64::NAN, all))[0] - 0.5).abs() < 1e-12);
    assert_eq!(Layout::from_old(4, 4, 0.5, all).groups.len(), 1);
    let l = Layout::from_old(4, 5, 0.5, |conv| conv == c(5));
    assert_eq!(kinds(&l, l.focused), vec![chat(5)]);
    assert!(Layout::from_old(-1, -2, 0.5, all).groups[0].tabs.is_empty());
}

/// Every case of the retired `restore::plan` table (usable chats 4 and 7) has its layout here.
#[test]
fn the_old_prefs_cover_every_case_of_the_old_restore_plan() {
    let usable = |conv: ConversationId| matches!(conv.0, 4 | 7);
    // (stored open, stored split) -> the chats of the groups in reading order
    let table: [((i64, i64), Vec<i64>); 9] = [
        ((4, 7), vec![4, 7]),
        ((4, 0), vec![4]),
        ((0, 0), vec![]),
        // The first chat is gone: the second opens as the only chat.
        ((9, 7), vec![7]),
        // The second is gone: the first opens alone.
        ((4, 9), vec![4]),
        ((9, 8), vec![]),
        // Only a split was stored (a hand edit): it opens alone.
        ((0, 7), vec![7]),
        // The same chat twice is one chat.
        ((4, 4), vec![4]),
        // Nonsense ids are none.
        ((-4, -7), vec![]),
    ];
    for ((open, split), want) in table {
        let l = Layout::from_old(open, split, 0.5, usable);
        l.check().expect("valid");
        let got: Vec<i64> = l
            .reading_order()
            .iter()
            .filter_map(|g| l.group(*g).and_then(|g| g.shown_chat()))
            .map(|c| c.0)
            .collect();
        assert_eq!(got, want, "{open} {split}");
        if want.len() == 2 {
            assert_eq!(
                l.focused,
                l.reading_order()[0],
                "the left group ends focused"
            );
        }
    }
}

/// A group keeps its slot for its life: a swap exchanges places only, a close leaves the
/// survivor where it is.
#[test]
fn a_group_keeps_its_slot_through_a_swap_and_a_close() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, chat(2), At::Beside);
    assert_eq!(l.group_in_slot(0).and_then(|g| g.shown_chat()), Some(c(1)));
    assert_eq!(l.group_in_slot(1).and_then(|g| g.shown_chat()), Some(c(2)));
    let (a, b) = (group_of(&l, &chat(1)), group_of(&l, &chat(2)));
    let focused = l.focused;
    assert!(l.swap(a, b).is_empty());
    assert_eq!(l.reading_order(), vec![b, a]);
    l.check().expect("valid");
    assert_eq!(l.group(a).expect("a").slot, 0);
    assert_eq!(l.group(b).expect("b").slot, 1);
    assert_eq!(l.focused, focused);
    // The left group (b, slot 1) closes: the survivor stays in slot 0 (a), and the other way
    // round a lone group keeps slot 1.
    let t = tab_id(&l, &chat(2));
    l.close(t);
    l.check().expect("valid");
    assert_eq!(l.groups.len(), 1);
    assert_eq!(l.groups[0].slot, 0);
    pinned(&mut l, chat(3), At::Beside);
    let t = tab_id(&l, &chat(1));
    l.close(t);
    l.check().expect("valid");
    assert_eq!(l.groups.len(), 1);
    assert_eq!(l.groups[0].slot, 1, "a lone group keeps slot 1");
}

// ---- properties ----

#[derive(Clone, Debug)]
enum Op {
    Open(u8, bool, u8, u8, u8),
    Pin(u8),
    Activate(u8),
    Close(u8),
    Move(u8, u8, u8, bool),
    Split(u8, u8, u8),
    Focus(u8),
    Swap(u8, u8),
    Cycle(u8, bool, bool),
    Reopen,
    Forget(u8),
    Merged(u8, u8),
    Resize(u8, u8),
    Drag(u8, u16),
    SetPlace(u8),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        6 => (any::<u8>(), any::<bool>(), any::<u8>(), any::<u8>(), any::<u8>())
            .prop_map(|(a, b, c, d, e)| Op::Open(a, b, c, d, e)),
        1 => any::<u8>().prop_map(Op::Pin),
        2 => any::<u8>().prop_map(Op::Activate),
        3 => any::<u8>().prop_map(Op::Close),
        2 => (any::<u8>(), any::<u8>(), any::<u8>(), any::<bool>()).prop_map(|(a, b, c, d)| Op::Move(a, b, c, d)),
        2 => (any::<u8>(), any::<u8>(), any::<u8>()).prop_map(|(a, b, c)| Op::Split(a, b, c)),
        1 => any::<u8>().prop_map(Op::Focus),
        1 => (any::<u8>(), any::<u8>()).prop_map(|(a, b)| Op::Swap(a, b)),
        1 => (any::<u8>(), any::<bool>(), any::<bool>()).prop_map(|(a, b, c)| Op::Cycle(a, b, c)),
        1 => Just(Op::Reopen),
        1 => any::<u8>().prop_map(Op::Forget),
        1 => (any::<u8>(), any::<u8>()).prop_map(|(a, b)| Op::Merged(a, b)),
        1 => (any::<u8>(), any::<u8>()).prop_map(|(a, b)| Op::Resize(a, b)),
        1 => (any::<u8>(), 0u16..2000).prop_map(|(a, b)| Op::Drag(a, b)),
        1 => any::<u8>().prop_map(Op::SetPlace),
    ]
}

fn kind_of(x: u8) -> TabKind {
    match x % 20 {
        n @ 0..=9 => chat(i64::from(n) + 1),
        10 => person(1),
        11 => person(2),
        12 => TabKind::GroupPage(c(1)),
        13 => TabKind::GroupPage(c(2)),
        14 => TabKind::Settings,
        15 => viewer(1, 1),
        16 => viewer(2, 2),
        17 => TabKind::Search,
        n => chat(i64::from(n)),
    }
}

fn edge_of(x: u8) -> Edge4 {
    [Edge4::Left, Edge4::Right, Edge4::Top, Edge4::Bottom][(x % 4) as usize]
}

fn pick_group(l: &Layout, x: u8) -> GroupId {
    l.groups[x as usize % l.groups.len()].id
}

fn pick_tab(l: &Layout, x: u8) -> Option<TabId> {
    let all: Vec<TabId> = l
        .groups
        .iter()
        .flat_map(|g| g.tabs.iter().map(|t| t.id))
        .collect();
    (!all.is_empty()).then(|| all[x as usize % all.len()])
}

const AREA_W: f64 = 1600.0;
const AREA_H: f64 = 900.0;

fn pick_divider(l: &Layout, x: u8) -> Option<DividerId> {
    let g = l.geometry(area(AREA_W, AREA_H), MINS);
    (!g.dividers.is_empty()).then(|| g.dividers[x as usize % g.dividers.len()].id.clone())
}

fn apply(l: &mut Layout, op: &Op) -> Effects {
    match *op {
        Op::Open(k, pin, at, g, e) => {
            let how = if pin { How::Pinned } else { How::Preview };
            let at = match at % 4 {
                0 => At::Focused,
                1 => At::Beside,
                2 => At::Group(pick_group(l, g)),
                _ => At::Edge(pick_group(l, g), edge_of(e)),
            };
            l.open(kind_of(k), how, at)
        }
        Op::Pin(t) => pick_tab(l, t).map(|t| l.pin(t)).unwrap_or_default(),
        Op::Activate(t) => pick_tab(l, t).map(|t| l.activate(t)).unwrap_or_default(),
        Op::Close(t) => pick_tab(l, t).map(|t| l.close(t)).unwrap_or_default(),
        Op::Move(t, g, i, pin) => {
            let g = pick_group(l, g);
            pick_tab(l, t)
                .map(|t| l.move_tab(t, g, i as usize % 5, pin))
                .unwrap_or_default()
        }
        Op::Split(t, g, e) => {
            let g = pick_group(l, g);
            pick_tab(l, t)
                .map(|t| l.split(t, g, edge_of(e)))
                .unwrap_or_default()
        }
        Op::Focus(g) => {
            let g = pick_group(l, g);
            l.focus(g)
        }
        Op::Swap(a, b) => {
            let (a, b) = (pick_group(l, a), pick_group(l, b));
            l.swap(a, b)
        }
        Op::Cycle(g, mru, fwd) => {
            let g = pick_group(l, g);
            l.cycle(g, if mru { Order::Mru } else { Order::Position }, fwd)
        }
        Op::Reopen => l.reopen_closed(),
        Op::Forget(x) => l.forget(c(i64::from(x % 10) + 1)),
        Op::Merged(a, b) => l.merged(c(i64::from(a % 10) + 1), c(i64::from(b % 10) + 1)),
        Op::Resize(d, s) => {
            if let Some(d) = pick_divider(l, d) {
                l.resize(&d, f64::from(s) / 255.0);
            }
            Vec::new()
        }
        Op::Drag(d, p) => {
            if let Some(d) = pick_divider(l, d) {
                l.drag_divider(&d, f64::from(p), area(AREA_W, AREA_H), MINS);
            }
            Vec::new()
        }
        Op::SetPlace(t) => {
            if let Some(t) = pick_tab(l, t) {
                l.set_place(t, Some(Place::Newest));
            }
            Vec::new()
        }
    }
}

/// What the source and the Qt layer would show after applying the effects one by one (the
/// source refuses a chat another pane still shows: `CoreSource::open_in_pane`).
#[derive(PartialEq, Debug, Default)]
struct Sim {
    shown: [Option<ConversationId>; 8],
    focus: Option<u8>,
}

fn sim_apply(sim: &mut Sim, fx: &Effects) {
    for op in fx {
        match op {
            PaneOp::Show { slot, conv, .. } => {
                let elsewhere = sim
                    .shown
                    .iter()
                    .enumerate()
                    .any(|(s, c)| s != *slot as usize && *c == Some(*conv));
                if !elsewhere {
                    sim.shown[*slot as usize] = Some(*conv);
                }
            }
            PaneOp::Drop { slot } => sim.shown[*slot as usize] = None,
            PaneOp::Focus { slot } => sim.focus = *slot,
        }
    }
}

fn sim_expected(l: &Layout) -> Sim {
    let mut sim = Sim::default();
    for g in &l.groups {
        sim.shown[g.slot as usize] = g.pane_chat();
    }
    sim.focus = l.focus_slot();
    sim
}

fn run(ops: &[Op]) -> Layout {
    let mut l = Layout::default();
    let mut sim = Sim::default();
    for o in ops {
        let fx = apply(&mut l, o);
        if let Err(e) = l.check() {
            panic!("{e} after {o:?}: {l:?}");
        }
        sim_apply(&mut sim, &fx);
        assert_eq!(sim, sim_expected(&l), "effects after {o:?}");
        let order_ok = fx.iter().map(|f| match f {
            PaneOp::Drop { .. } => 0,
            PaneOp::Show { .. } => 1,
            PaneOp::Focus { .. } => 2,
        });
        let v: Vec<_> = order_ok.collect();
        assert!(v.windows(2).all(|w| w[0] <= w[1]), "order of {fx:?}");
    }
    l
}

fn rects_tile(l: &Layout, a: Rect, mins: Mins) {
    let g = l.geometry(a, mins);
    assert_eq!(g.groups.len(), l.groups.len());
    let area_sum: f64 = g.groups.iter().map(|(_, r)| r.w * r.h).sum();
    assert!(
        (area_sum - a.w * a.h).abs() < 1e-6,
        "areas {area_sum} vs {}",
        a.w * a.h
    );
    for (_, r) in &g.groups {
        assert!(r.w >= 0.0 && r.h >= 0.0);
        assert!(r.x >= a.x - 1e-9 && r.y >= a.y - 1e-9);
        assert!(r.x + r.w <= a.x + a.w + 1e-9 && r.y + r.h <= a.y + a.h + 1e-9);
        if g.fits {
            assert!(
                r.w >= mins.group_w - 1.0 && r.h >= mins.group_h - 1.0,
                "{r:?}"
            );
        }
    }
    for (i, (_, p)) in g.groups.iter().enumerate() {
        for (_, q) in &g.groups[i + 1..] {
            let w = (p.x + p.w).min(q.x + q.w) - p.x.max(q.x);
            let h = (p.y + p.h).min(q.y + q.h) - p.y.max(q.y);
            assert!(w <= 1e-9 || h <= 1e-9, "overlap {p:?} {q:?}");
        }
    }
    assert_eq!(g.dividers.len(), l.groups.len() - 1);
}

#[test]
fn across_counts_the_groups_that_stand_side_by_side() {
    // One group, and a group with several tabs.
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, chat(2), At::Focused);
    assert_eq!(l.across(), 1);
    // A row of two, of three.
    assert_eq!(row(2).across(), 2);
    assert_eq!(row(3).across(), 3);
    // The grid: a row of [group, column of two] is two across.
    let mut grid = row(2);
    let g2 = group_of(&grid, &chat(2));
    pinned(&mut grid, chat(3), At::Edge(g2, Edge4::Bottom));
    assert_eq!(grid.groups.len(), 3);
    assert_eq!(grid.across(), 2);
    // A column of two rows of two is two across.
    let mut l = row(2);
    let g1 = group_of(&l, &chat(1));
    let g2 = group_of(&l, &chat(2));
    pinned(&mut l, chat(3), At::Edge(g1, Edge4::Bottom));
    pinned(&mut l, chat(4), At::Edge(g2, Edge4::Bottom));
    assert_eq!(l.groups.len(), 4);
    assert_eq!(l.across(), 2);
}

proptest! {
    #[test]
    fn random_operations_keep_every_invariant_and_the_effects_true(
        ops in proptest::collection::vec(op(), 0..60)
    ) {
        run(&ops);
    }

    #[test]
    fn the_saved_form_round_trips(ops in proptest::collection::vec(op(), 0..50)) {
        let l = run(&ops);
        let s = l.to_saved();
        let back = Layout::from_saved(&s, |_| true).expect("loads");
        back.check().expect("valid");
        prop_assert_eq!(back.to_saved(), s.clone());
        let transient = l.groups.iter().flat_map(|g| &g.tabs).any(|t| !t.kind.is_lasting());
        let empty = l.groups.iter().all(|g| g.tabs.is_empty());
        if !transient && !empty {
            prop_assert!(same_tree(&back.root, &l.root));
            prop_assert_eq!(back.focused, l.focused);
            prop_assert_eq!(back.groups.len(), l.groups.len());
            for (a, b) in back.groups.iter().zip(&l.groups) {
                prop_assert_eq!(a.slot, b.slot);
                prop_assert_eq!(
                    a.tabs.iter().map(|t| (t.kind.clone(), t.preview)).collect::<Vec<_>>(),
                    b.tabs.iter().map(|t| (t.kind.clone(), t.preview)).collect::<Vec<_>>()
                );
                prop_assert_eq!(a.active_tab().map(|t| t.kind.clone()), b.active_tab().map(|t| t.kind.clone()));
            }
        }
        // Chats that are gone: still a valid layout.
        let part = Layout::from_saved(&s, |conv| conv.0 % 3 != 0).expect("loads");
        part.check().expect("valid");
        prop_assert!(part.find_kind(&chat(3)).is_none());
    }

    #[test]
    fn any_old_prefs_make_a_valid_layout(
        open in -3i64..20,
        split in -3i64..20,
        width in prop_oneof![any::<f64>(), Just(f64::NAN), Just(f64::INFINITY), 0.0..1.0f64],
        mask in any::<u32>(),
    ) {
        let l = Layout::from_old(open, split, width, |conv| mask >> (conv.0.rem_euclid(32)) & 1 == 1);
        l.check().expect("valid");
        prop_assert!(l.groups.len() <= 2);
    }

    #[test]
    fn the_rects_tile_the_area(
        ops in proptest::collection::vec(op(), 0..60),
        w in 100u32..3000,
        h in 100u32..2000,
        mw in 50u32..400,
        mh in 50u32..300,
        x in -50i32..50,
    ) {
        let l = run(&ops);
        let a = Rect { x: f64::from(x), y: f64::from(x) / 2.0, w: f64::from(w), h: f64::from(h) };
        rects_tile(&l, a, Mins { group_w: f64::from(mw), group_h: f64::from(mh) });
    }
}

#[test]
fn settings_opens_pinned_after_the_active_tab_and_leaves_the_preview_alone() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, chat(2), At::Focused);
    preview(&mut l, chat(3));
    let first = tab_id(&l, &chat(1));
    let _ = l.activate(first);
    let fx = l.open_settings();
    l.check().expect("valid");
    let g = l.focused_group();
    let order: Vec<TabKind> = g.tabs.iter().map(|t| t.kind.clone()).collect();
    assert_eq!(order, vec![chat(1), TabKind::Settings, chat(2), chat(3)]);
    let s = &g.tabs[1];
    assert!(!s.preview && g.active == s.id);
    assert!(g.tabs[3].preview, "the preview tab stays a preview");
    // The chat it covered drops its pane.
    assert!(fx.iter().any(|op| matches!(op, PaneOp::Drop { .. })));
}

#[test]
fn a_second_settings_open_reveals_the_one_tab_where_it_stands() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, chat(2), At::Beside);
    let left = group_of(&l, &chat(1));
    let right = group_of(&l, &chat(2));
    let _ = l.focus(left);
    let _ = l.open_settings();
    let _ = l.focus(right);
    let _ = l.activate(tab_id(&l, &chat(2)));
    assert_eq!(l.focused, right);
    let _ = l.open_settings();
    l.check().expect("valid");
    assert_eq!(l.focused, left, "its group is focused");
    assert_eq!(
        l.group(left).expect("group").active,
        tab_id(&l, &TabKind::Settings)
    );
    let count = l
        .groups
        .iter()
        .flat_map(|g| &g.tabs)
        .filter(|t| t.kind == TabKind::Settings)
        .count();
    assert_eq!(count, 1);
}

#[test]
fn the_saved_form_keeps_the_settings_tab_in_a_second_group() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, chat(2), At::Beside);
    pinned(&mut l, chat(3), At::Focused);
    let _ = l.open_settings();
    pinned(&mut l, chat(4), At::Focused);
    let _ = l.activate(tab_id(&l, &TabKind::Settings));
    let text = l.to_saved();
    let back = Layout::from_saved(&text, |_| true).expect("loads");
    back.check().expect("valid");
    assert_eq!(back.to_saved(), text);
    let g = group_of(&back, &TabKind::Settings);
    assert_eq!(g, back.focused);
    assert_eq!(g, group_of(&l, &TabKind::Settings));
    let kinds: Vec<TabKind> = back
        .group(g)
        .expect("group")
        .tabs
        .iter()
        .map(|t| t.kind.clone())
        .collect();
    assert_eq!(kinds, vec![chat(2), chat(3), TabKind::Settings, chat(4)]);
    assert_eq!(
        back.group(g).expect("group").active,
        tab_id(&back, &TabKind::Settings)
    );
}

#[test]
fn a_details_tab_opens_as_a_preview_after_its_origin_and_pins_a_preview_origin() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    preview(&mut l, chat(2));
    assert!(l.is_preview_chat(c(2)));
    let fx = l.open_details(person(7), Some(c(2)));
    l.check().expect("valid");
    let g = l.focused_group();
    let order: Vec<TabKind> = g.tabs.iter().map(|t| t.kind.clone()).collect();
    assert_eq!(order, vec![chat(1), chat(2), person(7)]);
    assert!(
        !g.tabs[1].preview,
        "the origin chat's preview is pinned first"
    );
    assert!(g.tabs[2].preview && g.active == g.tabs[2].id);
    assert_eq!(g.tabs[2].origin, Some(c(2)));
    // The chat it covers drops its pane.
    assert!(fx.iter().any(|op| matches!(op, PaneOp::Drop { .. })));
}

#[test]
fn another_details_tab_closes_wherever_it_stands_and_is_not_remembered() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, chat(2), At::Beside);
    let _ = l.open_details(person(1), Some(c(1)));
    let _ = l.open_details(TabKind::GroupPage(c(2)), Some(c(2)));
    l.check().expect("valid");
    assert!(
        l.find_kind(&person(1)).is_none(),
        "one details tab in the window"
    );
    let (g, _) = l.find_kind(&TabKind::GroupPage(c(2))).expect("the new one");
    assert_eq!(g, group_of(&l, &chat(2)));
    // Ctrl+Shift+T brings back neither the replaced tab nor a closed one.
    let _ = l.reopen_closed();
    assert!(l.find_kind(&person(1)).is_none());
    let t = tab_id(&l, &TabKind::GroupPage(c(2)));
    let _ = l.close(t);
    let _ = l.reopen_closed();
    assert!(l.details_tab().is_none());
    l.check().expect("valid");
}

#[test]
fn a_second_open_of_the_same_page_reveals_the_one_tab() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, chat(2), At::Beside);
    let _ = l.open_details(person(1), Some(c(1)));
    let _ = l.activate(tab_id(&l, &chat(2)));
    let _ = l.open_details(person(1), Some(c(1)));
    l.check().expect("valid");
    assert_eq!(
        l.groups
            .iter()
            .flat_map(|g| &g.tabs)
            .filter(|t| t.kind.is_details())
            .count(),
        1
    );
    assert_eq!(l.focused, group_of(&l, &person(1)));
}

#[test]
fn back_shows_the_origin_and_closes_a_preview_details_tab_only() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    let _ = l.open_details(person(1), Some(c(1)));
    let _ = l.details_back();
    l.check().expect("valid");
    assert!(l.details_tab().is_none());
    assert_eq!(l.focused_group().shown_chat(), Some(c(1)));
    // A pinned details tab stays as a tab.
    let _ = l.open_details(person(1), Some(c(1)));
    let (_, t) = l.details_tab().expect("tab");
    let _ = l.pin(t);
    let _ = l.details_back();
    assert!(l.details_tab().is_some());
    assert_eq!(l.focused_group().shown_chat(), Some(c(1)));
    // No origin tab: the tab closes.
    l.set_details_origin(None);
    let _ = l.details_back();
    assert!(l.details_tab().is_none());
    l.check().expect("valid");
}

#[test]
fn a_request_stacks_only_when_the_details_tab_and_its_chat_are_both_shown() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    let _ = l.open_details(TabKind::GroupPage(c(1)), Some(c(1)));
    assert!(!l.details_stacks_for(c(1)), "the chat is behind the page");
    let page = tab_id(&l, &chat(1));
    let g = l.focused;
    let _ = l.split(page, g, Edge4::Right);
    l.check().expect("valid");
    assert!(l.details_stacks_for(c(1)));
    assert!(!l.details_stacks_for(c(2)), "another chat does not stack");
    // The page and its chat in one group again (the chat is behind it): no stacking.
    let t = tab_id(&l, &chat(1));
    let d = group_of(&l, &TabKind::GroupPage(c(1)));
    let _ = l.move_tab(t, d, 0, true);
    assert!(!l.details_stacks_for(c(1)));
}

#[test]
fn the_saved_form_keeps_a_details_tab_and_the_origin_right_before_it() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, chat(2), At::Focused);
    let _ = l.open_details(person(3), Some(c(2)));
    let text = l.to_saved();
    let r = Layout::from_saved(&text, |_| true).expect("reads");
    r.check().expect("valid");
    let (_, t) = r.details_tab().expect("kept");
    assert_eq!(r.tab(t).expect("tab").1.origin, Some(c(2)));
    assert_eq!(r.to_saved(), text);
    // The origin is dropped when its chat's tab is no longer right before it.
    let mut l2 = l.clone();
    let d = tab_id(&l2, &person(3));
    let g = l2.focused;
    let _ = l2.move_tab(d, g, 0, false);
    let r = Layout::from_saved(&l2.to_saved(), |_| true).expect("reads");
    let (_, t) = r.details_tab().expect("kept");
    assert_eq!(r.tab(t).expect("tab").1.origin, None);
    // A saved text with two details tabs keeps the first.
    let both = text.replace(
        r#""kind":{"Person""#,
        r#""kind":{"GroupPage":9},"preview":false},{"kind":{"Person""#,
    );
    let r = Layout::from_saved(&both, |_| true).expect("reads");
    r.check().expect("one details tab");
    // A restart keeps it too.
    let r = restored(&text, 0, 0, 0.5, |_| true);
    assert!(r.details_tab().is_some());
}

#[test]
fn a_person_tab_is_titled_with_the_name_and_a_group_page_with_the_group() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    let _ = l.open_details(person(5), Some(c(1)));
    let facts = |ids: &[ConversationId]| ids.iter().map(|_| None).collect();
    let named = |_: AccountId, _: &UserId| {
        Some(TabFacts {
            title: "Olena".into(),
            avatar_url: "image://x".into(),
            tint: "#112233".into(),
            unread: 0,
        })
    };
    let v = view_with_people(&l, area(1000.0, 600.0), MINS, &facts, &named);
    let row = v.all_tabs.iter().find(|t| t.kind == "person").expect("row");
    assert_eq!(row.title, "Olena");
    assert_eq!(row.avatar, "image://x");
    let d = v.details.expect("details row");
    assert_eq!(
        (d.kind, d.origin, d.before_chat, d.shown),
        ("person", 1, 1, true)
    );
    let plain = view_of(&l, area(1000.0, 600.0), MINS, &facts);
    assert!(
        !plain
            .all_tabs
            .iter()
            .find(|t| t.kind == "person")
            .expect("row")
            .title
            .is_empty()
    );
}

fn open_pic(l: &mut Layout, m: i64) -> Effects {
    let fx = l.open_viewer(
        MessageId(m),
        AttachmentId(m),
        format!("Picture {m}"),
        "image-x-generic".into(),
    );
    l.check().expect("valid");
    fx
}

#[test]
fn a_viewer_tab_opens_as_a_preview_after_its_origin_and_pins_a_preview_origin() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    preview(&mut l, chat(2));
    assert!(l.is_preview_chat(c(2)));
    open_pic(&mut l, 5);
    let g = l.focused_group();
    let order: Vec<&TabKind> = g.tabs.iter().map(|t| &t.kind).collect();
    assert!(matches!(
        order[..],
        [TabKind::Chat(_), TabKind::Chat(_), TabKind::Viewer { .. }]
    ));
    assert!(
        !g.tabs[1].preview,
        "the origin chat's preview is pinned first"
    );
    assert!(g.tabs[2].preview && g.active == g.tabs[2].id);
    assert_eq!(g.tabs[2].from, Some(g.tabs[1].id));
    assert_eq!(g.tabs[2].title, "Picture 5");
    // The chat of the viewer is the origin's.
    assert!(matches!(g.tabs[2].kind, TabKind::Viewer { conv, .. } if conv == c(2)));
}

#[test]
fn a_viewer_tab_in_another_group_closes_and_is_not_remembered() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    pinned(&mut l, chat(2), At::Beside);
    let g1 = group_of(&l, &chat(1));
    l.focus(g1);
    open_pic(&mut l, 5);
    assert_eq!(l.viewer_tab().map(|v| v.0), Some(g1));
    let g2 = group_of(&l, &chat(2));
    l.focus(g2);
    open_pic(&mut l, 6);
    let (vg, vt) = l.viewer_tab().expect("one viewer");
    assert_eq!(vg, g2, "the viewer is in the group of the open");
    let n = l
        .groups
        .iter()
        .flat_map(|g| &g.tabs)
        .filter(|t| matches!(t.kind, TabKind::Viewer { .. }))
        .count();
    assert_eq!(n, 1);
    assert!(matches!(
        l.tab(vt).map(|(_, t)| &t.kind),
        Some(TabKind::Viewer {
            message: MessageId(6),
            ..
        })
    ));
    // Neither it nor an earlier one comes back with Ctrl+Shift+T.
    let _ = l.close(vt);
    assert!(l.reopen_closed().is_empty());
    assert!(l.viewer_tab().is_none());
}

#[test]
fn a_second_open_where_the_viewer_is_shown_changes_the_picture_in_place() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    open_pic(&mut l, 5);
    let (_, t) = l.viewer_tab().expect("tab");
    open_pic(&mut l, 6);
    assert_eq!(l.viewer_tab().map(|v| v.1), Some(t), "the same tab");
    let tab = l.tab(t).expect("tab").1;
    assert!(matches!(
        tab.kind,
        TabKind::Viewer {
            message: MessageId(6),
            ..
        }
    ));
    assert_eq!(tab.title, "Picture 6");
    assert_eq!(l.focused_group().tabs.len(), 2);
    // From the chat's tab (the viewer hidden behind it) the viewer is made anew after the chat.
    let chat_tab = tab_id(&l, &chat(1));
    let _ = l.activate(chat_tab);
    open_pic(&mut l, 7);
    assert_eq!(l.focused_group().tabs.len(), 2);
    assert_eq!(l.focused_group().active, l.viewer_tab().expect("viewer").1);
    l.check().expect("valid");
}

#[test]
fn back_shows_the_origin_and_closes_a_preview_viewer_only() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    open_pic(&mut l, 5);
    let _ = l.viewer_back();
    l.check().expect("valid");
    assert!(l.viewer_tab().is_none());
    assert_eq!(l.focused_group().shown_chat(), Some(c(1)));
    // A pinned viewer tab stays.
    open_pic(&mut l, 5);
    let (_, t) = l.viewer_tab().expect("tab");
    let _ = l.pin(t);
    let _ = l.viewer_back();
    assert!(l.viewer_tab().is_some());
    assert_eq!(l.focused_group().shown_chat(), Some(c(1)));
    // The origin tab gone: Back closes the viewer.
    let _ = l.activate(t);
    let chat_tab = tab_id(&l, &chat(1));
    let _ = l.close(chat_tab);
    assert!(l.viewer_origin().is_none());
    let _ = l.viewer_back();
    assert!(l.viewer_tab().is_none());
    l.check().expect("valid");
}

#[test]
fn a_viewer_opened_from_the_details_tab_goes_back_to_it() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    let _ = l.open_details(person(1), Some(c(1)));
    open_pic(&mut l, 5);
    let (_, d) = l.details_tab().expect("details stays");
    assert!(!l.tab(d).expect("tab").1.preview, "the origin is pinned");
    let (_, v) = l.viewer_tab().expect("viewer");
    assert_eq!(l.tab(v).and_then(|(_, t)| t.from), Some(d));
    // The chat of a viewer opened there is the page's origin chat.
    assert!(
        matches!(l.tab(v).map(|(_, t)| &t.kind), Some(TabKind::Viewer { conv, .. }) if *conv == c(1))
    );
    let _ = l.viewer_back();
    assert!(l.viewer_tab().is_none());
    assert_eq!(l.focused_group().active, d);
}

#[test]
fn a_forgotten_chat_takes_its_viewer_tab_with_it() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    open_pic(&mut l, 5);
    let _ = l.forget(c(1));
    assert!(l.viewer_tab().is_none());
    l.check().expect("valid");
}

#[test]
fn a_viewer_tab_is_titled_as_handed_in_and_carries_its_icon_and_row() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    open_pic(&mut l, 5);
    let facts = |ids: &[ConversationId]| ids.iter().map(|_| None).collect();
    let v = view_of(&l, area(1000.0, 600.0), MINS, &facts);
    let row = v.all_tabs.iter().find(|t| t.kind == "viewer").expect("row");
    assert_eq!(row.title, "Picture 5");
    assert_eq!(row.avatar, "image-x-generic");
    let vr = v.viewer.expect("viewer row");
    assert!(vr.shown && vr.preview && vr.has_origin);
}

#[test]
fn a_viewer_keeps_the_pane_of_the_chat_it_came_from_but_that_chat_is_not_shown() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    let slot = l.focused_group().slot;
    let fx = open_pic(&mut l, 5);
    assert!(
        !fx.iter().any(|op| matches!(op, PaneOp::Drop { .. })),
        "the chat's rows stay for the viewer to follow its message: {fx:?}"
    );
    assert_eq!(l.focused_group().shown_chat(), None, "it is not on screen");
    assert_eq!(l.focused_group().pane_chat(), Some(c(1)));
    assert_eq!(l.focus_slot(), Some(slot));
    assert!(crate::layout::view::shown_slots(&l, true).is_empty());
    // Back shows the chat again with no pane operation: its pane never went.
    let fx = l.viewer_back();
    assert!(
        !fx.iter()
            .any(|op| matches!(op, PaneOp::Drop { .. } | PaneOp::Show { .. })),
        "{fx:?}"
    );
    // A viewer opened from the details tab holds no pane: the chat went with the page.
    let _ = l.open_details(person(1), Some(c(1)));
    let _ = open_pic(&mut l, 6);
    assert_eq!(l.focused_group().pane_chat(), None);
}

// ---- the Search tab (L8b) ----

#[test]
fn the_search_tab_opens_pinned_once_and_a_second_open_reveals_it_wherever_it_stands() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    preview(&mut l, chat(2));
    let _ = l.open_search("garden");
    l.check().expect("valid");
    let (g1, t) = l.search_tab().expect("the tab");
    let tab = l.tab(t).expect("tab").1;
    assert!(
        !tab.preview,
        "opened pinned: a list click's preview must not replace it"
    );
    assert_eq!(tab.title, "garden");
    assert_eq!(l.focused_group().active, t, "shown");
    // The chat preview was left alone and the tab stands right after the active tab (the preview).
    assert_eq!(kinds(&l, g1), vec![chat(1), chat(2), TabKind::Search]);
    // A list click's preview replaces the group's preview in place, the pinned Search tab stays.
    preview(&mut l, chat(3));
    assert_eq!(kinds(&l, g1), vec![chat(1), chat(3), TabKind::Search]);
    assert!(!l.tab(t).expect("still there").1.preview);
    // With no preview in the group a click's preview opens right after the shown Search tab.
    l.pin(tab_id(&l, &chat(3)));
    let _ = l.activate(t);
    preview(&mut l, chat(4));
    assert_eq!(
        kinds(&l, g1),
        vec![chat(1), chat(3), TabKind::Search, chat(4)]
    );
    assert!(!l.tab(t).expect("still there").1.preview);
    // The tab in another group: a second open shows it there and focuses that group, with no second tab.
    let _ = l.split(tab_id(&l, &chat(1)), g1, Edge4::Right);
    l.check().expect("valid");
    assert_ne!(l.focused, g1, "the new group has the focus");
    let _ = l.open_search("garden");
    l.check().expect("valid");
    let all: Vec<_> = l
        .groups
        .iter()
        .flat_map(|g| g.tabs.iter())
        .filter(|t| t.kind == TabKind::Search)
        .collect();
    assert_eq!(all.len(), 1, "one Search tab in the window");
    let (gs, ts) = l.search_tab().expect("the tab");
    assert_eq!(l.focused, gs);
    assert_eq!(l.group(gs).expect("group").active, ts);
}

#[test]
fn the_search_query_is_the_tabs_and_closing_the_tab_leaves_nothing_to_reopen() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    let _ = l.open_search("  ");
    assert_eq!(
        l.tab(tab_id(&l, &TabKind::Search)).expect("tab").1.title,
        ""
    );
    l.set_search_query(" garden ");
    assert_eq!(
        l.tab(tab_id(&l, &TabKind::Search)).expect("tab").1.title,
        "garden"
    );
    let _ = l.close_search();
    l.check().expect("valid");
    assert!(l.search_tab().is_none());
    assert!(l.closed.is_empty(), "a search is never reopened");
    assert!(l.reopen_closed().is_empty());
    // With no tab the query goes nowhere.
    l.set_search_query("x");
    assert!(l.search_tab().is_none());
    // Closing by the tab's own cross is the same.
    let _ = l.open_search("a");
    l.close(tab_id(&l, &TabKind::Search));
    assert!(l.closed.is_empty());
}

#[test]
fn the_saved_form_has_no_search_tab_after_an_open_search() {
    let mut l = Layout::default();
    pinned(&mut l, chat(1), At::Focused);
    let _ = l.open_search("garden");
    let s = l.to_saved();
    assert!(!s.contains("Search\"") && !s.contains("garden"), "{s}");
    let back = Layout::from_saved(&s, |_| true).expect("loads");
    assert!(back.search_tab().is_none());
}

/// `cargo xtask perf --layout <name>` writes these files into the measuring profile's preferences (xtask does not
/// depend on this crate, so the files are read here: they cannot drift from the saved form).
const PERF_GRID3: &str = include_str!("../../../../xtask/assets/perf-layout-grid3.json");
const PERF_TABS20: &str = include_str!("../../../../xtask/assets/perf-layout-tabs20.json");

#[test]
fn the_perf_layout_grid3_restores_as_three_chat_groups() {
    let l = Layout::from_saved(PERF_GRID3.trim(), |_| true).expect("loads");
    l.check().expect("valid");
    assert_eq!(l.groups.len(), 3);
    // Two side by side, the right one split in two rows: one group, then a column of two.
    assert_eq!(l.across(), 2);
    let chats: Vec<Vec<i64>> = l
        .reading_order()
        .iter()
        .map(|g| {
            let g = l.group(*g).expect("group");
            g.tabs
                .iter()
                .map(|t| t.kind.chat().expect("a chat").0)
                .collect()
        })
        .collect();
    assert_eq!(chats, vec![vec![1], vec![2], vec![3]]);
    assert!(
        l.groups
            .iter()
            .all(|g| g.tabs.len() == 1 && !g.tabs[0].preview)
    );
    assert_eq!(l.focused, l.reading_order()[0]);
    // The file is the saved form itself.
    assert_eq!(l.to_saved(), PERF_GRID3.trim());
}

#[test]
fn the_perf_layout_tabs20_restores_as_one_group_of_twenty_one_chat_tabs() {
    let l = Layout::from_saved(PERF_TABS20.trim(), |_| true).expect("loads");
    l.check().expect("valid");
    assert_eq!(l.groups.len(), 1);
    let g = &l.groups[0];
    assert_eq!(g.tabs.len(), 21);
    assert!(g.tabs.iter().all(|t| !t.preview && t.kind.chat().is_some()));
    // The last one is shown: 20 chat tabs are hidden.
    assert_eq!(g.active, g.tabs[20].id);
    assert_eq!(l.to_saved(), PERF_TABS20.trim());
}
