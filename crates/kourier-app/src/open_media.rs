//! Bookkeeping of `OpenMedia` answers (§8.6, §8.10), shared by every front-end: the Qt app and
//! the engine. Every answer goes to the oldest request for its attachment, and every answered
//! open needs one `CloseMedia`. Moved here from `kourier-qt` (it is Qt-free).

use std::collections::{HashMap, VecDeque};

use kourier_model::AttachmentId;

/// Who waits for one `OpenMedia` answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Waiter {
    /// A QML view with its request token.
    View(i64),
    /// `openExternally` / `openInSlicer`, with what the copy is for.
    External(ExternalTarget),
    /// Nobody any more: the copy is closed when it comes.
    Abandoned,
}

/// What a copy handed to another application is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExternalTarget {
    /// The desktop's default application (`externalReady`, then `openExternalUrl`).
    Default,
    /// The slicer of the table with this id (`kourier_app::slicers`).
    Slicer(&'static str),
    /// "Other Application…": the portal's chooser.
    Other,
}

/// Bookkeeping of `OpenMedia` requests (§8.6). Every answer names its attachment
/// (`MediaOpened`, or a failed `OpenMedia` with `ActionSubject::Attachment`) and belongs to
/// the oldest request for that attachment: the core serves opens on one ordered queue, so
/// several requests for one attachment are answered in the order they were sent. Every
/// answered open needs one `CloseMedia`.
#[derive(Debug, Default)]
pub struct MediaRequests {
    next: i64,
    /// Requests without an answer yet, oldest first.
    pending: VecDeque<(AttachmentId, Waiter)>,
    answered: HashMap<i64, AttachmentId>,
    /// Copies handed to other applications: closed with the conversation.
    kept: Vec<AttachmentId>,
}

/// What to do with one answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Emit `mediaOpened(token, url, movie)`.
    View(i64),
    /// Hand the copy over as the target says (`externalReady(attachment, url)` for the default).
    External(ExternalTarget),
    /// Close the copy at once.
    Close,
}

/// Requests that ended without a copy.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Unanswered {
    /// Views to tell (`mediaFailed(token)`); they may ask again.
    pub views: Vec<i64>,
    /// An `openExternally` among them: the user is told the file did not open.
    pub external: bool,
}

impl Unanswered {
    fn add(&mut self, waiter: Waiter) {
        match waiter {
            Waiter::View(token) => self.views.push(token),
            Waiter::External(_) => self.external = true,
            Waiter::Abandoned => {}
        }
    }
}

impl MediaRequests {
    /// A view asks for `id`; returns its token.
    pub fn request(&mut self, id: AttachmentId) -> i64 {
        self.next += 1;
        let token = self.next;
        self.pending.push_back((id, Waiter::View(token)));
        token
    }

    /// `openExternally` / `openInSlicer` ask for `id`.
    pub fn request_external(&mut self, id: AttachmentId, target: ExternalTarget) {
        self.pending.push_back((id, Waiter::External(target)));
    }

    /// The view of `token` went; returns the attachment to close when its copy was open. A
    /// request still waiting keeps its place, so its answer is closed when it comes.
    pub fn release(&mut self, token: i64) -> Option<AttachmentId> {
        if let Some(id) = self.answered.remove(&token) {
            return Some(id);
        }
        for (_, w) in &mut self.pending {
            if *w == Waiter::View(token) {
                *w = Waiter::Abandoned;
            }
        }
        None
    }

    /// The core opened a copy of `id`: it goes to the oldest request for `id`. Requests sent
    /// before that one can no longer be answered (their answers were lost with lagged events)
    /// and are returned; an answer nobody waits for is closed.
    pub fn opened(&mut self, id: AttachmentId) -> (Delivery, Unanswered) {
        let mut lost = Unanswered::default();
        let Some(at) = self.pending.iter().position(|(a, _)| *a == id) else {
            return (Delivery::Close, lost);
        };
        for (_, w) in self.pending.drain(..at) {
            lost.add(w);
        }
        let delivery = match self.pending.pop_front() {
            Some((_, Waiter::View(token))) => {
                self.answered.insert(token, id);
                Delivery::View(token)
            }
            Some((_, Waiter::External(target))) => {
                self.kept.push(id);
                Delivery::External(target)
            }
            Some((_, Waiter::Abandoned)) | None => Delivery::Close,
        };
        (delivery, lost)
    }

    /// An open failed. The core names the attachment: the oldest request for it is the one
    /// that failed, and every other request keeps waiting for its own answer. Without a name
    /// (`None`) it is the oldest request of all, as the core answers opens in order.
    pub fn failed(&mut self, id: Option<AttachmentId>) -> Unanswered {
        let mut failed = Unanswered::default();
        let at = match id {
            Some(id) => self.pending.iter().position(|(a, _)| *a == id),
            None => (!self.pending.is_empty()).then_some(0),
        };
        if let Some((_, w)) = at.and_then(|at| self.pending.remove(at)) {
            failed.add(w);
        }
        failed
    }

    /// Events were lost (a lagged channel): answers may be among them, so nobody waits any
    /// longer. Answers that still come are closed.
    pub fn lost(&mut self) -> Unanswered {
        let mut lost = Unanswered::default();
        for (_, w) in self.pending.drain(..) {
            lost.add(w);
        }
        lost
    }

    /// Takes the copies handed to other applications.
    pub fn take_kept(&mut self) -> Vec<AttachmentId> {
        std::mem::take(&mut self.kept)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_answered_open_is_closed_exactly_once() {
        let mut m = MediaRequests::default();
        let none = Unanswered::default;
        let a = AttachmentId(1);
        let t1 = m.request(a);
        let t2 = m.request(a);
        assert_ne!(t1, t2);
        // Answers go to the requests in order.
        assert_eq!(m.opened(a), (Delivery::View(t1), none()));
        // The second view went before its answer: the answer is closed at once.
        assert_eq!(m.release(t2), None);
        assert_eq!(m.opened(a), (Delivery::Close, none()));
        // The first view's copy closes when it goes, once.
        assert_eq!(m.release(t1), Some(a));
        assert_eq!(m.release(t1), None);
        // An unexpected answer is closed too.
        assert_eq!(m.opened(AttachmentId(9)), (Delivery::Close, none()));
        // External opens are kept until the conversation closes.
        m.request_external(a, ExternalTarget::Default);
        assert_eq!(
            m.opened(a),
            (Delivery::External(ExternalTarget::Default), none())
        );
        assert_eq!(m.take_kept(), vec![a]);
        assert!(m.take_kept().is_empty());
        assert!(m.pending.is_empty() && m.answered.is_empty());
    }

    #[test]
    fn a_failed_open_fails_the_request_for_its_attachment_and_can_be_retried() {
        let mut m = MediaRequests::default();
        let (a, b, c) = (AttachmentId(1), AttachmentId(2), AttachmentId(3));
        // Three requests wait.
        let ta = m.request(a);
        let tb = m.request(b);
        m.request_external(c, ExternalTarget::Default);
        // The failure names `b`: only its view is told, although `a` was asked for first.
        assert_eq!(
            m.failed(Some(b)),
            Unanswered {
                views: vec![tb],
                external: false
            }
        );
        // The others still get their own answers.
        assert_eq!(m.opened(a), (Delivery::View(ta), Unanswered::default()));
        assert_eq!(
            m.opened(c),
            (
                Delivery::External(ExternalTarget::Default),
                Unanswered::default()
            )
        );
        // Asking again for the attachment that failed is answered: nothing stale is in its way.
        let tb2 = m.request(b);
        assert_eq!(m.opened(b), (Delivery::View(tb2), Unanswered::default()));
        assert_eq!(m.release(tb2), Some(b));
        // Two requests for one attachment: a failure is the older one's.
        let t1 = m.request(a);
        let t2 = m.request(a);
        assert_eq!(m.failed(Some(a)).views, vec![t1]);
        assert_eq!(m.failed(Some(a)).views, vec![t2]);
        // A failed `openExternally` is reported as such; a view that went before its failure
        // is not told; a failure nobody waits for is nothing.
        m.request_external(c, ExternalTarget::Default);
        let gone = m.request(b);
        assert_eq!(m.release(gone), None);
        assert_eq!(
            m.failed(Some(c)),
            Unanswered {
                views: vec![],
                external: true
            }
        );
        assert_eq!(m.failed(Some(b)), Unanswered::default());
        assert_eq!(m.failed(Some(b)), Unanswered::default());
        assert_eq!(m.failed(Some(AttachmentId(99))), Unanswered::default());
        assert!(m.pending.is_empty());
        // A failure without a name is the oldest request's (the core answers in order).
        let t3 = m.request(a);
        let t4 = m.request(b);
        assert_eq!(m.failed(None).views, vec![t3]);
        assert_eq!(m.failed(None).views, vec![t4]);
        assert_eq!(m.failed(None), Unanswered::default());
    }

    #[test]
    fn requests_whose_answers_were_lost_are_failed_not_left_waiting() {
        let mut m = MediaRequests::default();
        let (a, b) = (AttachmentId(1), AttachmentId(2));
        // The answer for `a` was lost with lagged events: the answer for `b` shows it.
        let ta = m.request(a);
        m.request_external(a, ExternalTarget::Default);
        let tb = m.request(b);
        assert_eq!(
            m.opened(b),
            (
                Delivery::View(tb),
                Unanswered {
                    views: vec![ta],
                    external: true
                }
            )
        );
        // After a lag nobody waits; an answer that still comes is closed.
        let tc = m.request(a);
        let td = m.request(b);
        assert_eq!(
            m.lost(),
            Unanswered {
                views: vec![tc, td],
                external: false
            }
        );
        assert_eq!(m.opened(a), (Delivery::Close, Unanswered::default()));
        assert_eq!(m.release(tc), None);
        // The view answered before the lag still closes its copy.
        assert_eq!(m.release(tb), Some(b));
        assert!(m.pending.is_empty() && m.answered.is_empty());
    }
}
