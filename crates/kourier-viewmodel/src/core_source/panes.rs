//! Panes (N chats on screen at once), the viewmodel's half.
//!
//! [`CoreSource`] keeps the fields of ONE open chat, the pane in hand, exactly as before panes
//! existed. Every other pane's copy of those fields is a [`PaneState`] in `parked`, each with
//! its SLOT (0..[`MAX_PANES`], the layout's group slot; unique). One swap
//! ([`CoreSource::bring`]) exchanges the pane in hand with a parked one, so with `parked`
//! empty nothing here runs and no line of the single-chat code changed. `here` is the slot of
//! the pane in hand; it is the FOCUSED pane except during a visit ([`CoreSource::visit_pane`]),
//! which lends the in-hand fields to another pane so the ordinary helpers can work on it, or
//! while no chat has the focus ([`CoreSource::focus_pane`] with `None`).
//!
//! A chat is in at most one pane. Panes holding no chat do not exist, except the pane in hand
//! (which may be empty).

use super::*;

/// The per-open-chat fields of [`CoreSource`], for the pane that is not in hand.
///
/// THE RULE: a field of `CoreSource` that belongs to the open chat is listed here AND in
/// [`CoreSource::bring`]; a new one is added to both (the compiler checks the first
/// half through [`PaneState::new`], the test `pane_state_swaps_every_field` the second).
/// Fields of one-of-a-kind panels (person, group, gallery, revisions, search) and the
/// composer's notice are NOT per pane: the core keeps one of each.
pub(super) struct PaneState {
    /// The slot of the pane (unique among the panes; the layout's group slot).
    pub(super) slot: u8,
    pub(super) open: Option<ConversationId>,
    pub(super) detail_q: QueryTracker,
    pub(super) detail: Option<ConversationDetail>,
    pub(super) detail_seeded: bool,
    pub(super) timeline_q: QueryTracker,
    pub(super) fetching: Option<(u64, Fetch)>,
    pub(super) want_reload: bool,
    pub(super) want_older: bool,
    pub(super) want_newer: bool,
    pub(super) want_around: Option<MessageId>,
    pub(super) fetch_log: Vec<&'static str>,
    pub(super) around_hit: Option<MessageId>,
    pub(super) want_newest: bool,
    pub(super) following: bool,
    pub(super) window: Window,
    pub(super) read_more: ReadMore,
    pub(super) unread_from: Option<MessageId>,
    pub(super) flags_deadline: Option<Instant>,
    pub(super) last_marked: Option<(ConversationId, MessageId)>,
    pub(super) downloads: HashMap<AttachmentId, f32>,
    pub(super) send_phases: HashMap<MessageId, SendPhase>,
    pub(super) uploads: HashMap<AttachmentId, UploadBytes>,
    /// The marks of the rows (R3): per open chat, like the rows.
    pub(super) marks: std::cell::RefCell<MarkCache>,
}

impl PaneState {
    /// A closed pane in `slot` whose queries count from `base`.
    pub(super) fn new(slot: u8, base: u64) -> Self {
        Self {
            slot,
            open: None,
            detail_q: QueryTracker::with_base(MODEL_CONVERSATION, base),
            detail: None,
            detail_seeded: false,
            timeline_q: QueryTracker::with_base(MODEL_TIMELINE, base),
            fetching: None,
            want_reload: false,
            want_older: false,
            want_newer: false,
            want_around: None,
            fetch_log: Vec::new(),
            around_hit: None,
            want_newest: false,
            following: false,
            window: Window::default(),
            read_more: ReadMore::default(),
            unread_from: None,
            flags_deadline: None,
            last_marked: None,
            downloads: HashMap::new(),
            send_phases: HashMap::new(),
            uploads: HashMap::new(),
            marks: std::cell::RefCell::default(),
        }
    }

    /// The timeline holds an own message on its way.
    pub(super) fn sends_waiting(&self) -> bool {
        self.open.is_some() && self.window.rows.iter().any(|r| r.outbox.is_some())
    }
}

impl CoreSource {
    /// Exchanges every per-open-chat field of the pane in hand with the parked pane in `slot`
    /// and makes that pane the one in hand (`here = slot`; the old one is parked under its
    /// slot). Nothing when `slot` is `here` or no parked pane has it.
    pub(super) fn bring(&mut self, slot: u8) {
        use std::mem::swap;
        let Some(pane) = self.parked.iter_mut().find(|p| p.slot == slot) else {
            return;
        };
        swap(&mut self.open, &mut pane.open);
        swap(&mut self.detail_q, &mut pane.detail_q);
        swap(&mut self.detail, &mut pane.detail);
        swap(&mut self.detail_seeded, &mut pane.detail_seeded);
        swap(&mut self.timeline_q, &mut pane.timeline_q);
        swap(&mut self.fetching, &mut pane.fetching);
        swap(&mut self.want_reload, &mut pane.want_reload);
        swap(&mut self.want_older, &mut pane.want_older);
        swap(&mut self.want_newer, &mut pane.want_newer);
        swap(&mut self.want_around, &mut pane.want_around);
        swap(&mut self.fetch_log, &mut pane.fetch_log);
        swap(&mut self.around_hit, &mut pane.around_hit);
        swap(&mut self.want_newest, &mut pane.want_newest);
        swap(&mut self.following, &mut pane.following);
        swap(&mut self.window, &mut pane.window);
        swap(&mut self.read_more, &mut pane.read_more);
        swap(&mut self.unread_from, &mut pane.unread_from);
        swap(&mut self.flags_deadline, &mut pane.flags_deadline);
        swap(&mut self.last_marked, &mut pane.last_marked);
        swap(&mut self.downloads, &mut pane.downloads);
        swap(&mut self.send_phases, &mut pane.send_phases);
        swap(&mut self.uploads, &mut pane.uploads);
        swap(self.marks.get_mut(), pane.marks.get_mut());
        pane.slot = std::mem::replace(&mut self.here, slot);
    }

    /// A new pane's trackers count from a base of their own, so a token tells which pane
    /// asked, also after the panes swap or a pane is dropped and another made.
    fn next_pane_base(&mut self) -> u64 {
        self.pane_epoch += 1;
        self.pane_epoch << 40
    }

    /// The slot of the parked pane whose header or timeline query issued `token`. Every other
    /// tracker is global. Nothing during a visit.
    pub(super) fn parked_slot_of(&self, token: QueryToken) -> Option<u8> {
        if self.visiting.is_some() {
            return None;
        }
        self.parked
            .iter()
            .find(|p| match token.model {
                MODEL_CONVERSATION => p.detail_q.issued(token),
                MODEL_TIMELINE => p.timeline_q.issued(token),
                _ => false,
            })
            .map(|p| p.slot)
    }

    /// Starts a visit of the parked pane in `slot`; false (nothing done) during a visit, for
    /// the slot in hand or one with no parked pane.
    pub(super) fn begin_visit(&mut self, slot: u8) -> bool {
        if self.visiting.is_some()
            || slot == self.here
            || !self.parked.iter().any(|p| p.slot == slot)
        {
            return false;
        }
        self.visiting = Some(self.here);
        self.bring(slot);
        true
    }

    pub(super) fn visit_pane(&mut self, slot: u8) {
        self.begin_visit(slot);
    }

    pub(super) fn end_visit(&mut self) {
        let Some(home) = self.visiting else {
            return;
        };
        self.bring(home);
        self.visiting = None;
        self.send_presence();
    }

    /// The focused pane's slot (`here` outside a visit, the home slot inside one).
    pub(super) fn active_pane(&self) -> u8 {
        self.visiting.unwrap_or(self.here)
    }

    pub(super) fn pane_of(&self, id: ConversationId) -> Option<u8> {
        if self.open == Some(id) {
            Some(self.here)
        } else {
            self.parked
                .iter()
                .find(|p| p.open == Some(id))
                .map(|p| p.slot)
        }
    }

    /// Every pane with a chat, by slot.
    pub(super) fn panes(&self) -> Vec<(u8, ConversationId)> {
        let mut all: Vec<(u8, ConversationId)> = self
            .open
            .map(|c| (self.here, c))
            .into_iter()
            .chain(
                self.parked
                    .iter()
                    .filter_map(|p| p.open.map(|c| (p.slot, c))),
            )
            .collect();
        all.sort_unstable_by_key(|(slot, _)| *slot);
        all
    }

    /// The slots on screen (a narrow window shows one): their chats count for the notification
    /// rule only.
    pub(super) fn set_shown_slots(&mut self, slots: &[u8]) -> Changes {
        let mut slots = slots.to_vec();
        slots.sort_unstable();
        slots.dedup();
        if self.shown_all || self.shown_slots != slots {
            self.shown_all = false;
            self.shown_slots = slots;
            self.send_presence();
        }
        Changes::default()
    }

    /// The two-pane Qt layer's call: every slot shown, or only the slot in hand. L3 removes
    /// this wrapper of [`Self::set_shown_slots`].
    pub(super) fn set_side_shown(&mut self, shown: bool) -> Changes {
        if shown {
            if !self.shown_all {
                self.shown_all = true;
                self.send_presence();
            }
            Changes::default()
        } else {
            self.set_shown_slots(&[self.here])
        }
    }

    /// The chats on screen besides `visible`, sorted: the shown slots' chats while the chat
    /// page is visible, and the pane in hand's chat while no chat has the focus.
    pub(super) fn shown_chats(&self, visible: Option<ConversationId>) -> Vec<ConversationId> {
        if !self.chat_visible {
            return Vec::new();
        }
        let mut shown: Vec<ConversationId> = self
            .panes()
            .into_iter()
            .filter(|(slot, _)| self.shown_all || self.shown_slots.contains(slot))
            .map(|(_, c)| c)
            .chain(self.open.filter(|_| !self.chat_focused))
            .filter(|c| Some(*c) != visible)
            .collect();
        shown.sort_unstable();
        shown.dedup();
        shown
    }

    /// Focuses pane `slot` (brings it into hand; presence, mark read; [`Changes::pane`]), or,
    /// with `None`, the focused group shows no chat: the pane in hand stays in hand, nothing
    /// marks read and presence has no `visible`. Nothing during a visit or for a slot with no
    /// pane; nothing when the focus is there already.
    pub(super) fn focus_pane(&mut self, slot: Option<u8>) -> Changes {
        if self.visiting.is_some() {
            return Changes::default();
        }
        let Some(slot) = slot else {
            if !self.chat_focused {
                return Changes::default();
            }
            self.chat_focused = false;
            self.send_presence();
            return Changes {
                pane: true,
                ..Changes::default()
            };
        };
        if slot != self.here && !self.parked.iter().any(|p| p.slot == slot) {
            return Changes::default();
        }
        if slot == self.here && self.chat_focused {
            return Changes::default();
        }
        self.bring(slot);
        self.chat_focused = true;
        self.send_presence();
        self.maybe_mark_read();
        Changes {
            pane: true,
            ..Changes::default()
        }
    }

    /// A parked pane in `slot` with no chat, when there is none (internal, for the openers).
    fn ensure_pane(&mut self, slot: u8) {
        if slot != self.here && !self.parked.iter().any(|p| p.slot == slot) {
            let base = self.next_pane_base();
            self.parked.push(PaneState::new(slot, base));
        }
    }

    /// Opens `id` in pane `slot`, at `at` when given. The pane in hand: as `open_conversation`
    /// / `open_at`; a parked pane: a visit; a slot with no pane: a new parked pane, except when
    /// no pane holds a chat at all (the pane in hand is re-keyed to `slot`). The focus does not
    /// move. A chat another pane shows is refused (nothing changes).
    pub(super) fn open_in_pane(
        &mut self,
        slot: u8,
        id: ConversationId,
        at: Option<MessageId>,
    ) -> Changes {
        if self.visiting.is_some() || usize::from(slot) >= MAX_PANES {
            return Changes::default();
        }
        if self.pane_of(id).is_some_and(|p| p != slot) {
            return Changes::default();
        }
        let mut new_pane = false;
        if slot != self.here && !self.parked.iter().any(|p| p.slot == slot) {
            if self.panes().is_empty() {
                // Nothing is shown anywhere: the empty pane in hand takes the slot.
                self.here = slot;
                new_pane = true;
            } else {
                self.ensure_pane(slot);
                new_pane = true;
            }
        }
        let open = |src: &mut Self| match at {
            Some(m) => src.open_at_here(id, m),
            None => src.open_here(Some(id)),
        };
        let mut ch = if slot == self.here {
            open(self)
        } else {
            self.begin_visit(slot);
            let ch = open(self);
            self.end_visit();
            ch.moved_to(slot)
        };
        ch.pane |= new_pane;
        self.send_presence();
        ch
    }

    /// The two-pane Qt layer's call (L3 removes it): a pane shows `id`: focus it; else open it
    /// in slot 1, creating the pane, and focus it.
    pub(super) fn open_side(&mut self, id: ConversationId) -> Changes {
        if self.visiting.is_some() {
            return Changes::default();
        }
        if let Some(pane) = self.pane_of(id) {
            return self.focus_pane(Some(pane));
        }
        self.ensure_pane(1);
        let mut ch = self.focus_pane(Some(1));
        ch.merge(self.open_here(Some(id)));
        ch.pane = true;
        ch
    }

    /// The body of `open_conversation` for the pane in hand (no redirect to another pane).
    pub(super) fn open_here(&mut self, id: Option<ConversationId>) -> Changes {
        if id == self.open {
            return Changes::default();
        }
        let mut ch = self.close();
        let Some(id) = id else { return ch };
        self.open = Some(id);
        // The first frame already has the chat's title and composer; the answer corrects them.
        self.detail = self.seed_detail(id);
        self.detail_seeded = self.detail.is_some();
        self.request_detail();
        self.pump_timeline();
        self.send_presence();
        ch.timeline = true;
        ch.header = true;
        ch
    }

    /// The body of `open_at` for the pane in hand (no redirect to another pane).
    pub(super) fn open_at_here(&mut self, id: ConversationId, message: MessageId) -> Changes {
        if self.open == Some(id) {
            if self.window.loaded {
                // L1: a loaded row is shown at once; else the window moves around it.
                let ch = self.jump_to(message);
                if ch.jump.is_none() {
                    self.around_hit = Some(message);
                }
                return ch;
            }
            // The chat was opened a moment ago and its first page is still on its way: the
            // window around the hit takes its place, so no page at the newest messages lands
            // first and marks the chat read (B1). Nothing of that page is shown yet.
            self.timeline_q.reset();
            self.fetching = None;
            self.want_reload = false;
            self.want_newest = false;
            self.want_around = Some(message);
            self.around_hit = Some(message);
            self.pump_timeline();
            return Changes::default();
        }
        let mut ch = self.close();
        self.open = Some(id);
        // BEFORE the first page: the window opens around the hit and never at the newest
        // messages first (B1: that page would mark the chat read and send read receipts for
        // messages he has not seen; `maybe_mark_read` marks nothing while `has_newer`).
        self.want_around = Some(message);
        self.around_hit = Some(message);
        self.request_detail();
        self.pump_timeline();
        self.send_presence();
        ch.timeline = true;
        ch.header = true;
        ch
    }

    /// The slot of the parked pane with the lowest slot.
    fn lowest_parked(&self) -> Option<u8> {
        self.parked.iter().map(|p| p.slot).min()
    }

    /// Closes pane `slot`: its typing goes off; the pane in hand dropped brings the parked
    /// pane of the lowest slot into hand (none: it stays an empty pane). Without parked panes
    /// it closes the open chat.
    pub(super) fn close_pane(&mut self, slot: u8) -> Changes {
        if self.visiting.is_some() {
            return Changes::default();
        }
        if self.parked.is_empty() {
            // Only the slot in hand has a chat to close: a close of a slot with no pane is
            // nothing (L3b: it used to close the chat whatever the slot).
            return if slot == self.here {
                self.open_conversation(None)
            } else {
                Changes::default()
            };
        }
        if slot == self.here {
            self.drop_in_hand();
            Changes {
                timeline: true,
                header: true,
                pane: true,
                ..Changes::default()
            }
        } else if self.parked.iter().any(|p| p.slot == slot) {
            self.drop_parked(slot);
            Changes {
                pane: true,
                ..Changes::default()
            }
        } else {
            Changes::default()
        }
    }

    /// The two panes exchange slot numbers (rows, queries and trackers stay with their
    /// chats). Both must exist; nothing during a visit.
    pub(super) fn swap_slots(&mut self, a: u8, b: u8) -> Changes {
        let exists = |s: &Self, x: u8| x == s.here || s.parked.iter().any(|p| p.slot == x);
        if self.visiting.is_some() || a == b || !exists(self, a) || !exists(self, b) {
            return Changes::default();
        }
        let flip = |x: &mut u8| {
            if *x == a {
                *x = b;
            } else if *x == b {
                *x = a;
            }
        };
        flip(&mut self.here);
        for p in &mut self.parked {
            flip(&mut p.slot);
        }
        Changes {
            pane: true,
            ..Changes::default()
        }
    }

    /// The typing "on" of a chat that goes: told off.
    fn typing_off_for(&mut self, conv: Option<ConversationId>) {
        if let Some(conv) = conv
            && self.typing_sent.is_some_and(|(c, _)| c == conv)
        {
            self.typing_sent = None;
            self.send(UiCommand::SetTyping { conv, on: false });
        }
    }

    /// The parked pane in `slot` is gone.
    fn drop_parked(&mut self, slot: u8) {
        let Some(i) = self.parked.iter().position(|p| p.slot == slot) else {
            return;
        };
        let gone = self.parked.remove(i).open;
        self.typing_off_for(gone);
        self.send_presence();
    }

    /// The pane in hand is gone (closed, or its chat went): the parked pane of the lowest slot
    /// moves into hand.
    fn drop_in_hand(&mut self) {
        self.drop_in_hand_preferring(None);
    }

    /// [`Self::drop_in_hand`], bringing the parked pane in slot `prefer` into hand when there
    /// is one (a merge into that pane's chat: the layout focuses the group that has it).
    fn drop_in_hand_preferring(&mut self, prefer: Option<u8>) {
        let gone = self.open;
        self.typing_off_for(gone);
        self.revisions_shown = None;
        let next = prefer
            .filter(|s| self.parked.iter().any(|p| p.slot == *s))
            .or_else(|| self.lowest_parked());
        let Some(next) = next else {
            return;
        };
        let old = self.here;
        self.bring(next);
        // The dropped pane now sits parked under its old slot.
        if let Some(i) = self.parked.iter().position(|p| p.slot == old) {
            self.parked.remove(i);
        }
        self.send_presence();
        self.maybe_mark_read();
    }

    /// After an event: a pane whose chat went is dropped; a merge of one pane's chat into
    /// another's drops the merged-away pane (otherwise a parked pane switches by
    /// `panes[slot].switch_to`).
    pub(super) fn settle_panes(&mut self, event: &UiEvent, ch: &mut Changes) {
        if let UiEvent::ConversationMerged { from, into } = event
            && let Some(from_slot) = self.pane_of(*from)
        {
            if self.pane_of(*into).is_some() {
                if from_slot == self.here {
                    // The chat in hand became another pane's: that one survives.
                    ch.switch_to = None;
                    let old = self.here;
                    let into_slot = self.pane_of(*into);
                    self.drop_in_hand_preferring(into_slot);
                    ch.timeline = true;
                    ch.header = true;
                    ch.pane = true;
                    ch.panes[usize::from(old)] = PaneChanges::NONE;
                    ch.panes[usize::from(self.here)] = PaneChanges::NONE;
                } else {
                    self.drop_parked(from_slot);
                    ch.panes[usize::from(from_slot)] = PaneChanges::NONE;
                    ch.pane = true;
                }
            } else if from_slot != self.here {
                ch.panes[usize::from(from_slot)].switch_to = Some(*into);
            }
        }
        let gone: Vec<u8> = self
            .parked
            .iter()
            .filter(|p| p.open.is_none())
            .map(|p| p.slot)
            .collect();
        for slot in gone {
            self.drop_parked(slot);
            ch.panes[usize::from(slot)] = PaneChanges::NONE;
            ch.pane = true;
        }
        if !self.parked.is_empty() && self.open.is_none() {
            let old = self.here;
            self.drop_in_hand();
            ch.panes[usize::from(old)] = PaneChanges::NONE;
            ch.panes[usize::from(self.here)] = PaneChanges::NONE;
            ch.timeline = true;
            ch.header = true;
            ch.pane = true;
        }
    }

    /// `reload`'s part for the panes that are not in hand.
    pub(super) fn reload_parked(&mut self) -> Changes {
        let slots: Vec<u8> = self.parked.iter().map(|p| p.slot).collect();
        for slot in slots {
            if self.begin_visit(slot) {
                self.window.failed = false;
                self.request_detail();
                self.reload_timeline();
                self.end_visit();
            }
        }
        Changes::default()
    }

    /// One event with parked panes: the pane in hand reacts as ever (`on_event`, entered again
    /// with `in_event` set), then every parked pane ([`Self::side_reaction`]), and the panes
    /// settle (a chat that went, a merge: [`Self::settle_panes`]).
    pub(super) fn on_split_event(&mut self, event: &UiEvent) -> Changes {
        self.in_event = true;
        let mut ch = UiSource::on_event(self, event);
        self.in_event = false;
        if !self.parked.is_empty() {
            let slots: Vec<u8> = self.parked.iter().map(|p| p.slot).collect();
            for slot in slots {
                ch.merge(self.side_reaction(slot, event));
            }
            self.settle_panes(event, &mut ch);
        }
        ch
    }

    /// What an event does to the parked pane in `slot`: it visits that pane and repeats
    /// every reaction of `CoreSource::on_event` (for the pane in hand) that touches a per-pane field. The
    /// flags found go to [`Changes::panes`].
    ///
    /// Covered, with the arm of `on_event` each repeats (state shared by both panes is
    /// changed by that arm once and is not repeated here):
    /// - `AccountHold`, `ConnState`: the chat's account is the event's -> timeline lines
    ///   (waits) and, for `ConnState`, the header (the composer says when it cannot send).
    /// - `AccountsChanged`, `ContactsChanged`: header and timeline read again.
    /// - `ConversationsChanged`: header read again when the chat is named.
    /// - `ConversationsRemoved`: the chat closes (`settle_panes` then collapses the split).
    /// - `MessagesChanged`, `TimelineInvalidated`: the timeline reads again.
    /// - `Progress::Transmit` / `Upload` / `Download`: the send phase, the rings and lines,
    ///   the download percentage of the rows of that chat's window.
    /// - `Typing`, `HistoryProgress`: the header of that chat.
    /// - `QueryResult`: NOT here: `on_query_result` routes by the token's pane.
    /// - `ConversationMerged`: `settle_panes` (collapse or `panes[slot].switch_to`).
    ///
    /// Not covered, on purpose: the account and login events, transfers, notices, export,
    /// media, filters, saves and the gallery (global, or one-of-a-kind panels); the edit
    /// history refresh (its panel belongs to one pane); `CancelTooLate` (the composer's one
    /// notice slot is the active pane's: a note for the parked chat would offer Delete for
    /// Everyone in the wrong composer); the list read's archive move and mark-read (the active
    /// pane only).
    pub(super) fn side_reaction(&mut self, slot: u8, event: &UiEvent) -> Changes {
        if !self.begin_visit(slot) {
            return Changes::default();
        }
        let ch = match event {
            UiEvent::AccountHold { account, .. } => Changes {
                timeline: self.open_account() == Some(*account) && self.sends_waiting(),
                ..Changes::default()
            },
            UiEvent::ConnState { account, .. } => {
                let here = self.open_account() == Some(*account);
                Changes {
                    timeline: here && self.sends_waiting(),
                    header: here,
                    ..Changes::default()
                }
            }
            UiEvent::AccountsChanged | UiEvent::ContactsChanged { .. } => {
                self.request_detail();
                self.reload_timeline();
                Changes::default()
            }
            UiEvent::ConversationsChanged { ids } => {
                if self.open.is_some_and(|o| ids.contains(&o)) {
                    self.request_detail();
                }
                Changes::default()
            }
            UiEvent::ConversationsRemoved { ids } => {
                if self.open.is_some_and(|o| ids.contains(&o)) {
                    self.close()
                } else {
                    Changes::default()
                }
            }
            UiEvent::MessagesChanged { conv, .. } | UiEvent::TimelineInvalidated { conv } => {
                if self.open == Some(*conv) {
                    self.reload_timeline();
                }
                Changes::default()
            }
            UiEvent::Progress(Progress::Transmit {
                message,
                progress,
                phase,
            }) => {
                let mut ch = self.on_send_phase(*message, *phase);
                ch.merge(self.on_uploads_over(*message, *progress, *phase));
                ch
            }
            UiEvent::Progress(Progress::Upload {
                message,
                attachment,
                done,
                total,
            }) => self.on_upload_progress(*message, *attachment, *done, *total),
            UiEvent::Progress(Progress::Download {
                attachment,
                done,
                total,
            }) => Changes {
                timeline: self.pane_download_progress(*attachment, *done, *total),
                ..Changes::default()
            },
            UiEvent::Typing { conv, .. } | UiEvent::HistoryProgress { conv, .. } => Changes {
                header: self.open == Some(*conv),
                ..Changes::default()
            },
            _ => Changes::default(),
        };
        self.end_visit();
        ch.moved_to(slot)
    }
}
