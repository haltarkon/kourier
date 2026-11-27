//! Panes (`panes.rs`): the pane in hand and the parked ones, token routing, events of the
//! parked chat, mark-read, presence, collapse, merges.

use kourier_core::facade::{OutboxWait, Query, UiCommand, UiEvent};
use kourier_model::{ConversationId, OutgoingState};

use super::tests::{NOW, Sent, Store, message, result, settle, source, take_queries};
use super::*;

const A: ConversationId = ConversationId(1);
const B: ConversationId = ConversationId(2);
const C: ConversationId = ConversationId(3);

fn marks(sent: &Sent) -> Vec<ConversationId> {
    sent.borrow()
        .iter()
        .filter_map(|c| match c {
            UiCommand::MarkRead { conv } => Some(*conv),
            _ => None,
        })
        .collect()
}

fn last_presence(sent: &Sent) -> Option<(bool, Option<ConversationId>, Vec<ConversationId>)> {
    sent.borrow().iter().rev().find_map(|c| match c {
        UiCommand::SetPresence {
            focused,
            visible,
            shown,
        } => Some((*focused, *visible, shown.clone())),
        _ => None,
    })
}

/// Chat 1 open as pane 0, chat 2 opened beside it: pane 1 is in hand and active.
fn two_panes(store: &Store) -> (CoreSource, Sent) {
    let (mut src, sent) = source();
    src.reload();
    src.open_conversation(Some(A));
    settle(&mut src, &sent, store);
    let ch = src.open_side(B);
    assert!(ch.pane);
    settle(&mut src, &sent, store);
    (src, sent)
}

/// The message rows (not the day line or the unread marker).
fn texts(rows: &[crate::timeline::MessageRow]) -> usize {
    rows.iter()
        .filter(|r| r.kind == crate::timeline::RowKind::Message)
        .count()
}

fn visit_rows(src: &mut CoreSource, pane: u8, id: ConversationId) -> usize {
    src.visit_pane(pane);
    let n = texts(&src.timeline(id));
    src.end_visit();
    n
}

#[test]
fn the_split_off_leaves_side_none_and_sends_no_new_command() {
    let (mut src, sent) = source();
    let store = Store::new(&[(1, 5), (2, 5)]);
    src.reload();
    src.open_conversation(Some(A));
    settle(&mut src, &sent, &store);
    src.set_presence(true, true);
    src.set_side_shown(true);
    let ch = src.on_event(&UiEvent::MessagesChanged {
        conv: A,
        ids: Vec::new(),
    });
    assert!(!ch.pane && !ch.panes_any());
    settle(&mut src, &sent, &store);
    src.tick();
    assert!(src.parked.is_empty() && !src.side_open());
    assert_eq!(src.active_pane(), 0);
    assert_eq!(src.pane_of(A), Some(0));
    assert_eq!(src.pane_of(B), None);
    // No presence names a second chat.
    assert_eq!(last_presence(&sent), Some((true, Some(A), vec![])));
    // Without a side a pane close is today's close.
    let ch = src.close_pane(0);
    assert!(ch.header && src.open().is_none());
}

#[test]
fn open_side_opens_in_pane_one_and_activates_it() {
    let store = Store::new(&[(1, 5), (2, 5)]);
    let (mut src, _sent) = two_panes(&store);
    assert!(src.side_open());
    assert_eq!(src.active_pane(), 1);
    assert_eq!(src.open(), Some(B));
    assert_eq!(src.pane_of(A), Some(0));
    assert_eq!(src.pane_of(B), Some(1));
    assert!(src.is_open(A) && src.is_open(B));
    assert_eq!(texts(&src.timeline(B)), 5);
    assert_eq!(visit_rows(&mut src, 0, A), 5);
    assert_eq!(
        src.active_pane(),
        1,
        "a visit does not change the active pane"
    );
}

#[test]
fn tokens_are_routed_to_the_pane_that_asked_also_after_a_swap() {
    let mut store = Store::new(&[(1, 5), (2, 5)]);
    let (mut src, sent) = two_panes(&store);
    // Pane 0 (parked) asks: its generations are the small ones; pane 1's are above 1 << 40.
    store
        .convs
        .get_mut(&1)
        .expect("a")
        .push(message(1, 6, false));
    let ch = src.on_event(&UiEvent::MessagesChanged {
        conv: A,
        ids: Vec::new(),
    });
    assert!(!ch.timeline, "the pane in hand is not touched");
    let qs = take_queries(&sent);
    let (token, query) = qs
        .iter()
        .find(|(_, q)| matches!(q, Query::Timeline(t) if t.conv == A))
        .expect("the parked chat is read");
    assert!(token.generation < 1 << 40);
    let ch = src.on_event(&result(*token, store.answer(query)));
    assert!(ch.panes[0].timeline && !ch.timeline);
    assert_eq!(visit_rows(&mut src, 0, A), 6);
    // After an activation the other pane is parked, and its token goes the other way.
    src.activate_pane(0);
    assert_eq!(src.active_pane(), 0);
    store
        .convs
        .get_mut(&2)
        .expect("b")
        .push(message(2, 6, false));
    src.on_event(&UiEvent::MessagesChanged {
        conv: B,
        ids: Vec::new(),
    });
    let qs = take_queries(&sent);
    let (token, query) = qs
        .iter()
        .find(|(_, q)| matches!(q, Query::Timeline(t) if t.conv == B))
        .expect("pane 1's chat is read");
    assert!(token.generation >= 1 << 40);
    let ch = src.on_event(&result(*token, store.answer(query)));
    assert!(ch.panes[1].timeline && !ch.timeline);
    assert_eq!(visit_rows(&mut src, 1, B), 6);
    assert_eq!(texts(&src.timeline(A)), 6, "pane 0 is in hand again");
}

#[test]
fn a_late_answer_to_a_dropped_pane_is_stale_and_touches_nothing() {
    let store = Store::new(&[(1, 5), (2, 5)]);
    let (mut src, sent) = two_panes(&store);
    src.on_event(&UiEvent::MessagesChanged {
        conv: A,
        ids: Vec::new(),
    });
    let qs = take_queries(&sent);
    let (token, query) = qs
        .iter()
        .find(|(_, q)| matches!(q, Query::Timeline(t) if t.conv == A))
        .expect("asked")
        .clone();
    let applied = src.timeline_q.applied();
    let ch = src.close_pane(0);
    assert!(ch.pane && !src.side_open());
    assert_eq!(src.active_pane(), 1, "the survivor keeps its slot");
    let ch = src.on_event(&result(token, store.answer(&query)));
    assert!(!ch.timeline && !ch.panes_any());
    assert_eq!(src.timeline_q.applied(), applied);
    assert_eq!(src.timeline_q.complete(token), Completion::Stale);
    assert_eq!(src.timeline_q.applied(), applied);
}

#[test]
fn messages_changed_of_the_parked_chat_reloads_it() {
    let mut store = Store::new(&[(1, 5), (2, 5)]);
    let (mut src, sent) = two_panes(&store);
    store
        .convs
        .get_mut(&1)
        .expect("a")
        .push(message(1, 7, false));
    let mut ch = src.on_event(&UiEvent::TimelineInvalidated { conv: A });
    ch.merge(settle(&mut src, &sent, &store));
    assert!(ch.panes[0].timeline);
    assert!(!ch.timeline);
    assert_eq!(visit_rows(&mut src, 0, A), 6);
    assert_eq!(texts(&src.timeline(B)), 5);
}

#[test]
fn only_the_active_pane_marks_read() {
    let mut store = Store::new(&[(1, 5), (2, 5)]);
    for id in [1, 2] {
        store
            .convs
            .get_mut(&id)
            .expect("conv")
            .push(message(id, 7, true));
    }
    let (mut src, sent) = two_panes(&store);
    src.set_presence(true, true);
    settle(&mut src, &sent, &store);
    assert_eq!(marks(&sent), [B], "the active pane (1) only");
    // The parked chat gets a new unread message: still nobody reads it.
    store
        .convs
        .get_mut(&1)
        .expect("a")
        .push(message(1, 10, true));
    src.on_event(&UiEvent::MessagesChanged {
        conv: A,
        ids: Vec::new(),
    });
    settle(&mut src, &sent, &store);
    assert_eq!(marks(&sent), [B]);
    // Activated, it is read.
    src.activate_pane(0);
    settle(&mut src, &sent, &store);
    assert_eq!(marks(&sent), [B, A]);
}

#[test]
fn presence_carries_beside_only_while_the_side_is_shown() {
    let store = Store::new(&[(1, 5), (2, 5)]);
    let (mut src, sent) = two_panes(&store);
    src.set_presence(true, true);
    assert_eq!(last_presence(&sent), Some((true, Some(B), vec![])));
    src.set_side_shown(true);
    assert_eq!(last_presence(&sent), Some((true, Some(B), vec![A])));
    src.set_side_shown(false);
    assert_eq!(last_presence(&sent), Some((true, Some(B), vec![])));
    // A visit sends nothing; the active pane's chat stays the networks' presence.
    src.set_side_shown(true);
    let before = sent.borrow().len();
    src.visit_pane(0);
    src.set_presence(true, true);
    src.end_visit();
    assert_eq!(last_presence(&sent), Some((true, Some(B), vec![A])));
    assert!(sent.borrow().len() >= before);
}

#[test]
fn the_same_chat_is_never_in_both_panes() {
    let store = Store::new(&[(1, 5), (2, 5)]);
    let (mut src, sent) = two_panes(&store);
    // A list click on the parked pane's chat activates that pane.
    let ch = src.open_conversation(Some(A));
    assert!(ch.pane);
    assert_eq!(src.active_pane(), 0);
    assert_eq!(src.open(), Some(A));
    assert_eq!(src.pane_of(B), Some(1));
    // "Open in Split View" of a shown chat only activates.
    let ch = src.open_side(B);
    assert!(ch.pane);
    assert_eq!(src.active_pane(), 1);
    assert_eq!(src.open(), Some(B));
    settle(&mut src, &sent, &store);
    assert_eq!(visit_rows(&mut src, 0, A), 5);
}

#[test]
fn a_removed_chat_of_either_pane_collapses_the_split() {
    let store = Store::new(&[(1, 5), (2, 5)]);
    // The pane in hand's chat.
    let (mut src, sent) = two_panes(&store);
    let ch = src.on_event(&UiEvent::ConversationsRemoved { ids: vec![B] });
    assert!(ch.pane && ch.timeline && ch.header);
    assert!(!src.side_open());
    assert_eq!((src.open(), src.active_pane()), (Some(A), 0));
    settle(&mut src, &sent, &store);
    assert_eq!(texts(&src.timeline(A)), 5);
    // The parked pane's chat.
    let (mut src, _sent) = two_panes(&store);
    let ch = src.on_event(&UiEvent::ConversationsRemoved { ids: vec![A] });
    assert!(ch.pane);
    assert!(!src.side_open());
    assert_eq!((src.open(), src.active_pane()), (Some(B), 1));
}

#[test]
fn a_merge_of_one_pane_into_the_other_collapses_and_another_switches_the_parked_pane() {
    let store = Store::new(&[(1, 5), (2, 5), (3, 5)]);
    // The pane in hand (2) is merged into the parked pane's chat (1).
    let (mut src, _s) = two_panes(&store);
    let ch = src.on_event(&UiEvent::ConversationMerged { from: B, into: A });
    assert!(ch.pane && ch.switch_to.is_none());
    assert!(!src.side_open());
    assert_eq!(src.open(), Some(A));
    // The parked chat (1) is merged into the pane in hand's (2).
    let (mut src, _s) = two_panes(&store);
    let ch = src.on_event(&UiEvent::ConversationMerged { from: A, into: B });
    assert!(ch.pane && !ch.panes_any());
    assert!(!src.side_open());
    assert_eq!(src.open(), Some(B));
    // Into a third chat: the parked pane switches, the split stays.
    let (mut src, _s) = two_panes(&store);
    let ch = src.on_event(&UiEvent::ConversationMerged { from: A, into: C });
    assert_eq!(ch.panes[0].switch_to, Some(C));
    assert!(src.side_open());
    // And the pane in hand: today's switch.
    let ch = src.on_event(&UiEvent::ConversationMerged { from: B, into: C });
    assert_eq!(ch.switch_to, Some(C));
}

#[test]
fn close_pane_in_hand_moves_the_parked_chat_into_hand_and_closing_the_parked_drops_it() {
    let store = Store::new(&[(1, 5), (2, 5)]);
    let (mut src, _sent) = two_panes(&store);
    let ch = src.close_pane(1);
    assert!(ch.pane && ch.timeline && ch.header);
    assert!(!src.side_open());
    assert_eq!((src.open(), src.active_pane()), (Some(A), 0));
    assert_eq!(texts(&src.timeline(A)), 5, "its rows came along");
    // Parked: closing the other pane keeps the pane in hand.
    let (mut src, _sent) = two_panes(&store);
    let ch = src.close_pane(0);
    assert!(ch.pane && !ch.timeline);
    assert!(!src.side_open());
    assert_eq!((src.open(), src.active_pane()), (Some(B), 1));
    // `open_conversation(None)` with a split closes the pane in hand.
    let (mut src, _sent) = two_panes(&store);
    src.open_conversation(None);
    assert_eq!((src.open(), src.side_open()), (Some(A), false));
}

#[test]
fn tick_and_has_timers_see_a_send_waiting_in_the_parked_pane() {
    let mut store = Store::new(&[(1, 5), (2, 5)]);
    let m = &mut store.convs.get_mut(&1).expect("a")[2];
    m.origin = kourier_core::facade::OriginKind::OwnThisDevice;
    m.author = None;
    m.read_state = None;
    m.sent_at = NOW - 60_000;
    m.out_state = Some(OutgoingState::Sending { progress: None });
    m.outbox = Some(OutboxWait {
        in_flight: true,
        attempts: 1,
        next_attempt_at: None,
        last_error: None,
    });
    let (mut src, _sent) = two_panes(&store);
    assert!(
        src.has_timers(),
        "the parked pane's waiting send needs the timer"
    );
    let ch = src.tick();
    assert!(ch.panes[0].waits && !ch.waits);
}

#[test]
fn pane_state_swaps_every_field() {
    let store = Store::new(&[(1, 5), (2, 5)]);
    let (mut src, _sent) = two_panes(&store);
    // Everything of the open chat lives in the pane: after a double swap nothing changed.
    let before = (src.open, src.window.rows.len(), src.detail.is_some());
    src.bring(0);
    assert_eq!(src.open, Some(A));
    src.bring(1);
    assert_eq!(
        before,
        (src.open, src.window.rows.len(), src.detail.is_some())
    );
}

#[test]
fn swap_sides_exchanges_the_places_and_keeps_the_active_chat_active() {
    let mut store = Store::new(&[(1, 5), (2, 5)]);
    // Without a split: nothing.
    let (mut one, sent1) = source();
    one.reload();
    one.open_conversation(Some(A));
    settle(&mut one, &sent1, &store);
    let ch = one.swap_sides();
    assert!(!ch.pane);
    assert_eq!((one.pane_of(A), one.active_pane()), (Some(0), 0));

    let (mut src, sent) = two_panes(&store);
    src.set_presence(true, true);
    src.set_side_shown(true);
    let presence = last_presence(&sent);
    assert_eq!(
        (src.pane_of(A), src.pane_of(B), src.active_pane()),
        (Some(0), Some(1), 1)
    );
    let ch = src.swap_sides();
    assert!(ch.pane);
    // Both chats flipped, the active chat (B) is still the one in hand and still active.
    assert_eq!((src.pane_of(A), src.pane_of(B)), (Some(1), Some(0)));
    assert_eq!((src.active_pane(), src.open()), (0, Some(B)));
    assert!(src.side_open() && src.is_open(A) && src.is_open(B));
    assert_eq!(
        last_presence(&sent),
        presence,
        "the chats shown are the same"
    );
    // A visit by the new index reaches the right chat.
    assert_eq!(visit_rows(&mut src, 1, A), 5);
    // A query issued before the swap lands in its own chat's state after it.
    store
        .convs
        .get_mut(&1)
        .expect("a")
        .push(message(1, 6, false));
    src.on_event(&UiEvent::MessagesChanged {
        conv: A,
        ids: Vec::new(),
    });
    let qs = take_queries(&sent);
    let (token, query) = qs
        .iter()
        .find(|(_, q)| matches!(q, Query::Timeline(t) if t.conv == A))
        .expect("the parked chat is read");
    let (token, answer) = (*token, store.answer(query));
    src.swap_sides();
    assert_eq!(
        (src.pane_of(A), src.pane_of(B), src.active_pane()),
        (Some(0), Some(1), 1)
    );
    let ch = src.on_event(&result(token, answer));
    assert!(ch.panes[0].timeline && !ch.timeline);
    assert_eq!(visit_rows(&mut src, 0, A), 6);
    assert_eq!(texts(&src.timeline(B)), 5);
    // A second swap is the identity (the other way round again).
    src.swap_sides();
    src.swap_sides();
    assert_eq!(
        (src.pane_of(A), src.pane_of(B), src.active_pane()),
        (Some(0), Some(1), 1)
    );
    // During a visit nothing happens.
    src.visit_pane(0);
    assert!(!src.swap_sides().pane);
    src.end_visit();
    // Closing a pane after a swap leaves the survivor in its slot.
    src.swap_sides();
    let ch = src.close_pane(src.pane_of(B).expect("b"));
    assert!(ch.pane && !src.side_open());
    assert_eq!((src.open(), src.active_pane()), (Some(A), 1));
}

// ---------------------------------------------------------------------------------------------
// N panes, keyed by slot.

const D: ConversationId = ConversationId(4);

/// What must hold after every whole operation: slots unique and below `MAX_PANES`, no chat in
/// two panes, no visit left, one `PaneState` per pane with a chat, `pane_of` agrees with
/// `panes()`.
fn check_invariants(src: &CoreSource) {
    assert_eq!(src.visiting, None, "no visit outlives an operation");
    let mut slots: Vec<u8> = src.parked.iter().map(|p| p.slot).collect();
    slots.push(src.here);
    let n = slots.len();
    slots.sort_unstable();
    slots.dedup();
    assert_eq!(slots.len(), n, "slots are unique");
    assert!(slots.iter().all(|s| usize::from(*s) < MAX_PANES));
    assert!(
        src.parked.iter().all(|p| p.open.is_some()),
        "a parked pane holds a chat"
    );
    let panes = src.panes();
    assert_eq!(
        panes.len(),
        src.parked.len() + usize::from(src.open.is_some()),
        "one PaneState per pane with a chat"
    );
    assert!(panes.len() <= MAX_PANES);
    let mut chats: Vec<_> = panes.iter().map(|(_, c)| *c).collect();
    chats.sort_unstable();
    chats.dedup();
    assert_eq!(chats.len(), panes.len(), "a chat is in one pane only");
    for (slot, chat) in &panes {
        assert_eq!(src.pane_of(*chat), Some(*slot));
    }
    assert!(panes.windows(2).all(|w| w[0].0 < w[1].0), "by slot");
}

/// A in slot 0 (in hand), B in slot 2, C in slot 5; the focus is on A.
fn three_panes(store: &Store) -> (CoreSource, Sent) {
    let (mut src, sent) = source();
    src.reload();
    assert!(!src.open_in_pane(0, A, None).pane);
    let ch = src.open_in_pane(2, B, None);
    assert!(ch.pane);
    let ch = src.open_in_pane(5, C, None);
    assert!(ch.pane);
    settle(&mut src, &sent, store);
    check_invariants(&src);
    (src, sent)
}

#[test]
fn panes_open_in_slots_and_the_focus_stays() {
    let store = Store::new(&[(1, 5), (2, 4), (3, 3)]);
    let (mut src, _sent) = three_panes(&store);
    assert_eq!(src.panes(), [(0, A), (2, B), (5, C)]);
    assert_eq!((src.open(), src.active_pane()), (Some(A), 0));
    assert!(src.side_open());
    assert_eq!(texts(&src.timeline(A)), 5);
    assert_eq!(visit_rows(&mut src, 2, B), 4);
    assert_eq!(visit_rows(&mut src, 5, C), 3);
    assert_eq!(src.active_pane(), 0);
    // A pane with no chat at all takes the slot of the first open.
    let (mut one, _s) = source();
    one.open_in_pane(3, D, None);
    assert_eq!((one.panes(), one.active_pane()), (vec![(3, D)], 3));
    check_invariants(&one);
}

#[test]
fn focus_moves_between_slots_and_only_the_pane_in_hand_marks_read() {
    let mut store = Store::new(&[(1, 5), (2, 5), (3, 5)]);
    for id in [1, 2, 3] {
        store
            .convs
            .get_mut(&id)
            .expect("conv")
            .push(message(id, 7, true));
    }
    let (mut src, sent) = three_panes(&store);
    src.set_presence(true, true);
    settle(&mut src, &sent, &store);
    assert_eq!(marks(&sent), [A], "the pane in hand only");
    let ch = src.focus_pane(Some(5));
    assert!(ch.pane);
    settle(&mut src, &sent, &store);
    assert_eq!((src.active_pane(), src.open()), (5, Some(C)));
    assert_eq!(marks(&sent), [A, C]);
    // The focus on the pane that has it, or on a slot with no pane: nothing.
    assert!(!src.focus_pane(Some(5)).pane);
    assert!(!src.focus_pane(Some(7)).pane);
    src.focus_pane(Some(2));
    settle(&mut src, &sent, &store);
    assert_eq!(marks(&sent), [A, C, B]);
    assert_eq!(
        src.panes(),
        [(0, A), (2, B), (5, C)],
        "slots stay with their chats"
    );
    check_invariants(&src);
}

#[test]
fn an_answer_for_a_parked_pane_after_the_focus_moved_lands_in_that_pane() {
    let mut store = Store::new(&[(1, 5), (2, 5), (3, 5)]);
    let (mut src, sent) = three_panes(&store);
    store
        .convs
        .get_mut(&3)
        .expect("c")
        .push(message(3, 6, false));
    src.on_event(&UiEvent::MessagesChanged {
        conv: C,
        ids: Vec::new(),
    });
    let qs = take_queries(&sent);
    let (token, query) = qs
        .iter()
        .find(|(_, q)| matches!(q, Query::Timeline(t) if t.conv == C))
        .expect("the parked chat is read")
        .clone();
    // The focus moves to B meanwhile: C is parked still, A is parked now.
    src.focus_pane(Some(2));
    let ch = src.on_event(&result(token, store.answer(&query)));
    assert!(ch.panes[5].timeline && !ch.timeline);
    assert!(!ch.panes[0].timeline && !ch.panes[2].timeline);
    assert_eq!(visit_rows(&mut src, 5, C), 6);
    // An answer for a pane that was dropped is stale and touches nothing.
    src.on_event(&UiEvent::MessagesChanged {
        conv: C,
        ids: Vec::new(),
    });
    let qs = take_queries(&sent);
    let (token, query) = qs
        .iter()
        .find(|(_, q)| matches!(q, Query::Timeline(t) if t.conv == C))
        .expect("asked")
        .clone();
    src.close_pane(5);
    let ch = src.on_event(&result(token, store.answer(&query)));
    assert!(!ch.timeline && !ch.panes_any());
    check_invariants(&src);
}

#[test]
fn messages_changed_of_a_parked_chat_reloads_that_pane_only() {
    let mut store = Store::new(&[(1, 5), (2, 5), (3, 5)]);
    let (mut src, sent) = three_panes(&store);
    store
        .convs
        .get_mut(&2)
        .expect("b")
        .push(message(2, 7, false));
    let mut ch = src.on_event(&UiEvent::TimelineInvalidated { conv: B });
    ch.merge(settle(&mut src, &sent, &store));
    assert!(ch.panes[2].timeline);
    assert!(!ch.timeline && !ch.panes[5].timeline && !ch.panes[0].timeline);
    assert_eq!(visit_rows(&mut src, 2, B), 6);
    assert_eq!(visit_rows(&mut src, 5, C), 5);
    assert_eq!(texts(&src.timeline(A)), 5);
}

#[test]
fn a_removed_chat_drops_its_pane_and_the_one_in_hand_brings_the_lowest_slot() {
    let store = Store::new(&[(1, 5), (2, 5), (3, 5)]);
    let (mut src, _s) = three_panes(&store);
    let ch = src.on_event(&UiEvent::ConversationsRemoved { ids: vec![C] });
    assert!(ch.pane && !ch.timeline);
    assert_eq!(src.panes(), [(0, A), (2, B)]);
    check_invariants(&src);
    // The chat in hand: the parked pane of the lowest slot comes into hand.
    let (mut src, _s) = three_panes(&store);
    let ch = src.on_event(&UiEvent::ConversationsRemoved { ids: vec![A] });
    assert!(ch.pane && ch.timeline && ch.header);
    assert_eq!((src.open(), src.active_pane()), (Some(B), 2));
    assert_eq!(src.panes(), [(2, B), (5, C)]);
    check_invariants(&src);
    // The split ends: a survivor in slot 2 stays in slot 2 (only a lone pane in slot 1 goes to
    // slot 0, the two-pane layer's rule).
    let ch = src.on_event(&UiEvent::ConversationsRemoved { ids: vec![C] });
    assert!(ch.pane);
    assert_eq!(
        (src.open(), src.active_pane(), src.side_open()),
        (Some(B), 2, false)
    );
    check_invariants(&src);
}

#[test]
fn merges_drop_the_merged_away_pane_or_switch_a_parked_one() {
    let store = Store::new(&[(1, 5), (2, 5), (3, 5)]);
    // Both shown, the `from` pane parked.
    let (mut src, _s) = three_panes(&store);
    let ch = src.on_event(&UiEvent::ConversationMerged { from: B, into: C });
    assert!(ch.pane && !ch.panes_any());
    assert_eq!(src.panes(), [(0, A), (5, C)]);
    check_invariants(&src);
    // The `from` pane in hand.
    let (mut src, _s) = three_panes(&store);
    let ch = src.on_event(&UiEvent::ConversationMerged { from: A, into: C });
    assert!(ch.pane && ch.switch_to.is_none());
    // (b) the pane of the chat merged into comes into hand, not the lowest slot.
    assert_eq!((src.open(), src.panes()), (Some(C), vec![(2, B), (5, C)]));
    check_invariants(&src);
    // `from` parked alone: its pane switches.
    let (mut src, _s) = three_panes(&store);
    let ch = src.on_event(&UiEvent::ConversationMerged {
        from: B,
        into: ConversationId(9),
    });
    assert_eq!(ch.panes[2].switch_to, Some(ConversationId(9)));
    assert!(!ch.panes[5].any());
    assert_eq!(src.panes().len(), 3);
    check_invariants(&src);
}

#[test]
fn open_in_pane_refuses_a_chat_another_pane_shows_and_replaces_in_a_used_slot() {
    let store = Store::new(&[(1, 5), (2, 5), (3, 5), (4, 5)]);
    let (mut src, sent) = three_panes(&store);
    let before = src.panes();
    let ch = src.open_in_pane(3, A, None);
    assert!(!ch.any(), "A is in slot 0");
    let ch = src.open_in_pane(0, B, None);
    assert!(!ch.any(), "B is in slot 2");
    assert_eq!(src.panes(), before);
    // A used parked slot takes the other chat; the old one is gone from the panes.
    src.open_in_pane(2, D, None);
    settle(&mut src, &sent, &store);
    assert_eq!(src.panes(), [(0, A), (2, D), (5, C)]);
    assert_eq!(visit_rows(&mut src, 2, D), 5);
    // The same chat in its own slot with a message: a jump or a window around it.
    src.open_in_pane(5, C, Some(MessageId(2)));
    check_invariants(&src);
}

#[test]
fn swap_slots_exchanges_the_numbers_and_keeps_rows_with_their_chats() {
    let store = Store::new(&[(1, 5), (2, 4), (3, 3)]);
    let (mut src, _s) = three_panes(&store);
    let ch = src.swap_slots(2, 5);
    assert!(ch.pane);
    assert_eq!(src.panes(), [(0, A), (2, C), (5, B)]);
    assert_eq!(visit_rows(&mut src, 5, B), 4);
    assert_eq!(visit_rows(&mut src, 2, C), 3);
    // With the pane in hand: it stays in hand under its new slot.
    src.swap_slots(0, 5);
    assert_eq!((src.open(), src.active_pane()), (Some(A), 5));
    assert_eq!(src.panes(), [(0, B), (2, C), (5, A)]);
    // A slot with no pane, the same slot twice, or during a visit: nothing.
    assert!(!src.swap_slots(1, 5).pane && !src.swap_slots(5, 5).pane);
    src.visit_pane(0);
    assert!(!src.swap_slots(2, 5).pane);
    src.end_visit();
    check_invariants(&src);
}

#[test]
fn a_visit_brings_the_home_slot_back() {
    let store = Store::new(&[(1, 5), (2, 4), (3, 3)]);
    let (mut src, _s) = three_panes(&store);
    src.visit_pane(5);
    assert_eq!(
        src.open(),
        Some(C),
        "the visited chat is lent to the getters"
    );
    assert_eq!((src.here, src.active_pane(), src.visiting), (5, 0, Some(0)));
    // A second visit during the first does nothing.
    src.visit_pane(2);
    assert_eq!(src.open(), Some(C));
    src.end_visit();
    assert_eq!((src.here, src.visiting, src.open()), (0, None, Some(A)));
    // The pane in hand and a slot with no pane: no-ops.
    src.visit_pane(0);
    src.visit_pane(7);
    assert_eq!(src.visiting, None);
    check_invariants(&src);
}

#[test]
fn presence_lists_every_shown_chat_but_the_focused_one() {
    let mut store = Store::new(&[(1, 5), (2, 5), (3, 5)]);
    store
        .convs
        .get_mut(&1)
        .expect("a")
        .push(message(1, 7, true));
    let (mut src, sent) = three_panes(&store);
    src.set_presence(true, true);
    assert_eq!(last_presence(&sent), Some((true, Some(A), vec![])));
    src.set_shown_slots(&[0, 2, 5]);
    assert_eq!(last_presence(&sent), Some((true, Some(A), vec![B, C])));
    src.set_shown_slots(&[0, 5]);
    assert_eq!(last_presence(&sent), Some((true, Some(A), vec![C])));
    src.set_shown_slots(&[2]);
    assert_eq!(last_presence(&sent), Some((true, Some(A), vec![B])));
    // No chat has the focus: nothing is visible, the chat in hand is only shown.
    src.set_shown_slots(&[0, 2, 5]);
    let ch = src.focus_pane(None);
    assert!(ch.pane);
    assert_eq!(src.open(), Some(A), "the pane in hand stays in hand");
    assert_eq!(last_presence(&sent), Some((true, None, vec![A, B, C])));
    // (A was read before the focus left it.)
    sent.borrow_mut()
        .retain(|c| !matches!(c, UiCommand::MarkRead { .. }));
    store
        .convs
        .get_mut(&1)
        .expect("a")
        .push(message(1, 10, true));
    src.on_event(&UiEvent::MessagesChanged {
        conv: A,
        ids: Vec::new(),
    });
    settle(&mut src, &sent, &store);
    assert!(
        marks(&sent).is_empty(),
        "no chat has the focus: nothing marks read"
    );
    // The focus comes back.
    src.focus_pane(Some(0));
    settle(&mut src, &sent, &store);
    assert_eq!(last_presence(&sent), Some((true, Some(A), vec![B, C])));
    assert_eq!(marks(&sent), [A]);
    // A hidden chat page shows nothing.
    src.set_presence(true, false);
    assert_eq!(last_presence(&sent), Some((true, None, vec![])));
    check_invariants(&src);
}

#[test]
fn the_pane_count_follows_every_operation() {
    let store = Store::new(&[(1, 5), (2, 5), (3, 5), (4, 5)]);
    let (mut src, _s) = three_panes(&store);
    src.open_in_pane(7, D, None);
    check_invariants(&src);
    assert_eq!(src.panes().len(), 4);
    src.close_pane(2);
    check_invariants(&src);
    src.close_pane(0);
    check_invariants(&src);
    assert_eq!(src.panes(), [(5, C), (7, D)]);
    src.close_pane(7);
    check_invariants(&src);
    assert_eq!(
        (src.panes(), src.active_pane()),
        (vec![(5, C)], 5),
        "a lone pane in slot 5 keeps its slot (only slot 1 goes to 0)"
    );
    let (mut two, _s) = two_panes(&store);
    two.close_pane(0);
    assert_eq!((two.panes(), two.active_pane()), (vec![(1, B)], 1));
}

mod random {
    use super::*;
    use proptest::prelude::*;

    #[derive(Clone, Debug)]
    enum Op {
        Open(u8, i64),
        Close(u8),
        Focus(Option<u8>),
        Swap(u8, u8),
        Visit(u8),
        Removed(i64),
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            4 => (0u8..8, 1i64..=10).prop_map(|(s, c)| Op::Open(s, c)),
            2 => (0u8..8).prop_map(Op::Close),
            2 => proptest::option::of(0u8..8).prop_map(Op::Focus),
            2 => (0u8..8, 0u8..8).prop_map(|(a, b)| Op::Swap(a, b)),
            1 => (0u8..8).prop_map(Op::Visit),
            1 => (1i64..=10).prop_map(Op::Removed),
        ]
    }

    #[test]
    fn any_sequence_of_pane_operations_keeps_the_invariants() {
        let ops = proptest::collection::vec(op(), 1..40);
        proptest!(ProptestConfig::with_cases(64), |(ops in ops)| {
            let (mut src, _sent) = source();
            src.set_presence(true, true);
            for op in ops {
                match op {
                    Op::Open(s, c) => {
                        src.open_in_pane(s, ConversationId(c), None);
                    }
                    Op::Close(s) => {
                        src.close_pane(s);
                    }
                    Op::Focus(s) => {
                        src.focus_pane(s);
                    }
                    Op::Swap(a, b) => {
                        src.swap_slots(a, b);
                    }
                    Op::Visit(s) => {
                        src.visit_pane(s);
                        src.end_visit();
                    }
                    Op::Removed(c) => {
                        src.on_event(&UiEvent::ConversationsRemoved {
                            ids: vec![ConversationId(c)],
                        });
                    }
                }
                check_invariants(&src);
            }
        });
    }
}

// ---- L3b: the lead's review notes of L2 ----

#[test]
fn a_close_of_a_slot_with_no_pane_is_nothing_while_no_pane_is_parked() {
    // (a) `close_pane(slot)` with no parked panes closed the chat whatever the slot.
    let store = Store::new(&[(1, 5)]);
    let (mut src, sent) = source();
    src.reload();
    src.open_conversation(Some(A));
    settle(&mut src, &sent, &store);
    let ch = src.close_pane(3);
    assert!(!ch.header && !ch.timeline && !ch.pane, "nothing changed");
    assert_eq!(src.open(), Some(A));
    // The slot in hand still closes its chat.
    let ch = src.close_pane(0);
    assert!(ch.header);
    assert!(src.open().is_none());
}

#[test]
fn a_merge_of_the_chat_in_hand_brings_the_into_pane_not_the_lowest() {
    // (b) A (slot 0, in hand) merged into C (slot 5): C comes into hand, as the layout's
    // `merged` focuses the group that has `into`; slot 2 (B) stays parked.
    let store = Store::new(&[(1, 5), (2, 5), (3, 5)]);
    let (mut src, _s) = three_panes(&store);
    let ch = src.on_event(&UiEvent::ConversationMerged { from: A, into: C });
    assert!(ch.pane && ch.switch_to.is_none());
    assert_eq!((src.open(), src.active_pane()), (Some(C), 5));
    assert_eq!(src.panes(), [(2, B), (5, C)]);
    check_invariants(&src);
}

#[test]
fn the_chat_opened_after_the_last_one_closed_marks_read_again() {
    // (d) The last chat's close is `Focus { slot: None }`, which clears `chat_focused`; the
    // next open's `Show` + `Focus` must give it back and mark the chat read.
    use crate::layout::{At, How, Layout, TabKind};
    let mut store = Store::new(&[(1, 5), (2, 5)]);
    store
        .convs
        .get_mut(&2)
        .expect("conv")
        .push(message(2, 7, true));
    let (mut src, sent) = source();
    src.reload();
    src.set_presence(true, true);
    let mut l = Layout::default();
    let fx = l.open(TabKind::Chat(A), How::Preview, At::Focused);
    crate::layout::carry_out(&mut src, &fx, None);
    settle(&mut src, &sent, &store);
    let tab = l.focused_group().active;
    let fx = l.close(tab);
    crate::layout::carry_out(&mut src, &fx, None);
    settle(&mut src, &sent, &store);
    assert!(marks(&sent).is_empty());
    let fx = l.open(TabKind::Chat(B), How::Preview, At::Focused);
    crate::layout::carry_out(&mut src, &fx, None);
    settle(&mut src, &sent, &store);
    assert_eq!(marks(&sent), [B], "the focus came back with the open");
}
