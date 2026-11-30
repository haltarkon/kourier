//! The bookkeeping of `media.open` (X4a part 2b): which client waits for which `OpenMedia`
//! answer, which copies each client holds, and which `CloseMedia` is due when something ends.
//!
//! The core counts opens per attachment (one plaintext file, deleted with the last close) and
//! answers them in order, naming only the attachment. So the hub keeps ONE
//! [`kourier_app::open_media::MediaRequests`] for every client: an answer goes to the oldest
//! request for its attachment, and every answered open gets exactly one `CloseMedia`, whoever
//! ends it (the client's `media.close`, its leaving, a timeout, an error while the copy is
//! looked at, the engine stopping). A copy another client still holds is never closed by this
//! one: each open is its own count in the core.
//!
//! This module holds no I/O: its methods say what the hub must send (`CloseMedia` for an
//! attachment, an error for a ticket), so the rules are tested without a core.

use std::collections::{BTreeMap, HashMap};

use kourier_app::open_media::{Delivery, MediaRequests, Unanswered};
use kourier_model::AttachmentId;

/// Who waits for one open, from the request to the end of the look at the copy.
#[derive(Clone, Copy, Debug)]
struct Wait {
    ticket: u64,
    conn: u32,
    attachment: AttachmentId,
}

/// The copy the hub must now look at (sniff its type, check its place) off its thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sniff {
    /// The request's token.
    pub token: i64,
    /// The client that asked.
    pub conn: u32,
    /// The request's ticket.
    pub ticket: u64,
}

/// What an `OpenMedia` answer asks of the hub.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Opened {
    /// The copy to look at: it is the answer to a request that is still waiting.
    pub sniff: Option<Sniff>,
    /// A copy nobody waits for: close it.
    pub close: Option<AttachmentId>,
    /// Tickets of requests that can no longer be answered (their answers were lost): answer
    /// each with an error.
    pub lost: Vec<u64>,
}

/// How the look at a copy ended for the hub.
#[derive(Debug, PartialEq, Eq)]
pub enum Looked {
    /// No such open any more (it timed out or its client left, and was closed then).
    Unknown,
    /// The client holds the copy now.
    Held,
    /// The copy is not to be handed out: close it.
    Close(AttachmentId),
}

/// The hub's open requests and held copies.
#[derive(Debug, Default)]
pub struct Opens {
    requests: MediaRequests,
    /// Requests by token, from the ask to the end of the look.
    waits: HashMap<i64, Wait>,
    /// The copies each client holds: the tokens of its answered opens, per attachment.
    held: HashMap<u32, BTreeMap<AttachmentId, Vec<i64>>>,
}

impl Opens {
    /// Requests of `conn` that wait for an answer or a look, plus copies it holds.
    pub fn count(&self, conn: u32) -> usize {
        self.waits.values().filter(|w| w.conn == conn).count()
            + self
                .held
                .get(&conn)
                .map_or(0, |h| h.values().map(Vec::len).sum())
    }

    /// `conn` asks for `attachment`; the answer is due for `ticket`. Returns the token.
    pub fn request(&mut self, conn: u32, ticket: u64, attachment: AttachmentId) -> i64 {
        let token = self.requests.request(attachment);
        self.waits.insert(
            token,
            Wait {
                ticket,
                conn,
                attachment,
            },
        );
        token
    }

    /// The command for `token` could not be sent (the core has stopped, so nothing is answered
    /// any more): it is forgotten.
    pub fn unsent(&mut self, token: i64) {
        self.waits.remove(&token);
        let _ = self.requests.release(token);
    }

    fn lost_tickets(&mut self, un: Unanswered) -> Vec<u64> {
        un.views
            .into_iter()
            .filter_map(|t| self.waits.remove(&t).map(|w| w.ticket))
            .collect()
    }

    /// The core opened a copy of `attachment`.
    pub fn on_opened(&mut self, attachment: AttachmentId) -> Opened {
        let (delivery, lost) = self.requests.opened(attachment);
        let mut out = Opened {
            lost: self.lost_tickets(lost),
            ..Opened::default()
        };
        match delivery {
            Delivery::View(token) => match self.waits.get(&token) {
                Some(w) => {
                    out.sniff = Some(Sniff {
                        token,
                        conn: w.conn,
                        ticket: w.ticket,
                    });
                }
                // Nobody knows the token any more: its copy is closed at once.
                None => out.close = self.requests.release(token).or(Some(attachment)),
            },
            // Nobody waits (or an external open: the engine has none): close.
            Delivery::Close | Delivery::External(_) => out.close = Some(attachment),
        }
        out
    }

    /// An open failed (`None`: the core named no attachment). Returns the tickets to answer
    /// with an error.
    pub fn on_failed(&mut self, attachment: Option<AttachmentId>) -> Vec<u64> {
        let un = self.requests.failed(attachment);
        self.lost_tickets(un)
    }

    /// The events of the core may have been lost: nobody waits for an answer any more.
    /// Returns the tickets to answer with an error. Answers that still come are closed.
    pub fn on_lagged(&mut self) -> Vec<u64> {
        let un = self.requests.lost();
        self.lost_tickets(un)
    }

    /// The look at the copy of `ticket` ended: `fit` when it passed and the client is still
    /// there to take it.
    pub fn looked(&mut self, ticket: u64, fit: bool) -> Looked {
        let Some(token) = self
            .waits
            .iter()
            .find(|(_, w)| w.ticket == ticket)
            .map(|(t, _)| *t)
        else {
            return Looked::Unknown;
        };
        let Some(w) = self.waits.remove(&token) else {
            return Looked::Unknown;
        };
        if fit {
            self.held
                .entry(w.conn)
                .or_default()
                .entry(w.attachment)
                .or_default()
                .push(token);
            Looked::Held
        } else {
            match self.requests.release(token) {
                Some(id) => Looked::Close(id),
                None => Looked::Unknown,
            }
        }
    }

    /// The request of `ticket` ran out of time: whatever it holds is closed. Returns the
    /// attachment to close, when its copy was already open.
    pub fn expired(&mut self, ticket: u64) -> Option<AttachmentId> {
        let token = self
            .waits
            .iter()
            .find(|(_, w)| w.ticket == ticket)
            .map(|(t, _)| *t)?;
        self.waits.remove(&token);
        self.requests.release(token)
    }

    /// `media.close`: one of `conn`'s opens of `attachment` ends. `Some` is the attachment to
    /// close in the core; `None` when `conn` holds no copy of it.
    pub fn close_one(&mut self, conn: u32, attachment: AttachmentId) -> Option<AttachmentId> {
        let held = self.held.get_mut(&conn)?;
        let tokens = held.get_mut(&attachment)?;
        let token = tokens.pop();
        if tokens.is_empty() {
            held.remove(&attachment);
        }
        self.requests.release(token?)
    }

    /// A client left (or the engine stops): everything of `conn` ends. Returns one attachment
    /// per copy to close, and the tickets it still waited for (forgotten here).
    pub fn leave(&mut self, conn: u32) -> Vec<AttachmentId> {
        let mut close = Vec::new();
        let waiting: Vec<i64> = self
            .waits
            .iter()
            .filter(|(_, w)| w.conn == conn)
            .map(|(t, _)| *t)
            .collect();
        for token in waiting {
            self.waits.remove(&token);
            // A request still queued in the core is closed when its answer comes; one whose
            // copy is open is closed now.
            close.extend(self.requests.release(token));
        }
        for (_, tokens) in self.held.remove(&conn).unwrap_or_default() {
            for token in tokens {
                close.extend(self.requests.release(token));
            }
        }
        close
    }

    /// Requests that wait, and copies held, for every client (what the tests look at).
    #[cfg(test)]
    fn totals(&self) -> (usize, usize) {
        (
            self.waits.len(),
            self.held
                .values()
                .map(|h| h.values().map(Vec::len).sum::<usize>())
                .sum(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: AttachmentId = AttachmentId(1);
    const B: AttachmentId = AttachmentId(2);

    /// One client asks, the answer comes, the look passes.
    fn open(o: &mut Opens, conn: u32, ticket: u64, a: AttachmentId) {
        o.request(conn, ticket, a);
        let got = o.on_opened(a);
        assert_eq!(got.sniff.map(|s| (s.conn, s.ticket)), Some((conn, ticket)));
        assert_eq!(o.looked(ticket, true), Looked::Held);
    }

    #[test]
    fn two_clients_each_get_an_answer_and_a_close_is_one_open() {
        let mut o = Opens::default();
        let (t1, t2) = (o.request(1, 10, A), o.request(2, 11, A));
        assert_ne!(t1, t2);
        // The answers go to the requests in the order they were asked.
        let first = o.on_opened(A);
        assert_eq!(first.sniff.unwrap().conn, 1);
        let second = o.on_opened(A);
        assert_eq!(second.sniff.unwrap().conn, 2);
        assert_eq!(o.looked(10, true), Looked::Held);
        assert_eq!(o.looked(11, true), Looked::Held);
        assert_eq!(o.count(1), 1);
        // Client 1 closes: one CloseMedia, client 2 still holds its own.
        assert_eq!(o.close_one(1, A), Some(A));
        assert_eq!(o.close_one(1, A), None);
        assert_eq!(o.count(2), 1);
        assert_eq!(o.leave(2), vec![A]);
        assert_eq!(o.totals(), (0, 0));
    }

    #[test]
    fn a_client_that_leaves_closes_every_copy_it_holds_and_waits_for() {
        let mut o = Opens::default();
        open(&mut o, 1, 10, A);
        open(&mut o, 1, 11, A);
        open(&mut o, 2, 12, B);
        // One still waits for the core.
        o.request(1, 13, B);
        let mut closed = o.leave(1);
        closed.sort();
        // Two copies of A; the waiting request of B closes when its answer comes.
        assert_eq!(closed, vec![A, A]);
        // That answer (B) goes to client 1's abandoned request, then client 2's copy stays.
        let late = o.on_opened(B);
        assert_eq!(late.close, Some(B));
        assert_eq!(o.count(2), 1);
        assert_eq!(o.totals(), (0, 1));
    }

    #[test]
    fn a_timeout_closes_a_copy_that_was_open_and_forgets_one_that_was_not() {
        let mut o = Opens::default();
        // Still waiting for the core: nothing to close now, the answer is closed when it comes.
        o.request(1, 10, A);
        assert_eq!(o.expired(10), None);
        let late = o.on_opened(A);
        assert_eq!((late.sniff, late.close), (None, Some(A)));
        // The core answered, the look is running: the copy is open and is closed.
        o.request(1, 11, A);
        assert!(o.on_opened(A).sniff.is_some());
        assert_eq!(o.expired(11), Some(A));
        // The late end of the look finds nothing.
        assert_eq!(o.looked(11, true), Looked::Unknown);
        assert_eq!(o.totals(), (0, 0));
    }

    #[test]
    fn a_look_that_fails_closes_the_copy_once() {
        let mut o = Opens::default();
        o.request(1, 10, A);
        assert!(o.on_opened(A).sniff.is_some());
        assert_eq!(o.looked(10, false), Looked::Close(A));
        assert_eq!(o.looked(10, false), Looked::Unknown);
        assert_eq!(o.totals(), (0, 0));
    }

    #[test]
    fn a_failure_answers_the_request_for_its_attachment_only() {
        let mut o = Opens::default();
        o.request(1, 10, A);
        o.request(2, 11, B);
        assert_eq!(o.on_failed(Some(B)), vec![11]);
        assert_eq!(o.on_failed(Some(B)), Vec::<u64>::new());
        assert_eq!(o.on_opened(A).sniff.unwrap().ticket, 10);
    }

    #[test]
    fn lost_events_end_every_wait_and_late_answers_are_closed() {
        let mut o = Opens::default();
        open(&mut o, 3, 12, A);
        o.request(1, 10, A);
        o.request(2, 11, B);
        let mut lost = o.on_lagged();
        lost.sort();
        assert_eq!(lost, vec![10, 11]);
        // Answers that still come belong to nobody.
        assert_eq!(o.on_opened(A).close, Some(A));
        assert_eq!(o.on_opened(B).close, Some(B));
        // The copy client 3 holds is its own and stays.
        assert_eq!(o.count(3), 1);
        assert_eq!(o.close_one(3, A), Some(A));
    }

    #[test]
    fn an_answer_that_skips_earlier_requests_loses_them() {
        let mut o = Opens::default();
        o.request(1, 10, A);
        o.request(2, 11, B);
        // B is answered although A was asked first: A's answer was lost.
        let got = o.on_opened(B);
        assert_eq!(got.sniff.unwrap().ticket, 11);
        assert_eq!(got.lost, vec![10]);
    }

    #[test]
    fn a_command_that_was_not_sent_leaves_nothing_behind() {
        let mut o = Opens::default();
        let t = o.request(1, 10, A);
        o.unsent(t);
        assert_eq!(o.count(1), 0);
        assert_eq!(o.totals(), (0, 0));
    }
}
