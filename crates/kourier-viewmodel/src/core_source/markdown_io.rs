//! Prepared text and Markdown (X3): sending a [`Text`] the caller made, and the Markdown forms
//! of an edit. The Qt composer keeps sending plain text through [`UiSource::send_text`].

use super::*;
use crate::markdown_in::{self, Allow};
use crate::markdown_keep;

/// What [`CoreSource::edit_target_markdown`] offered to one editor of one message, with the
/// names it wrote the mentions with. Every editor has its own offer and gives its id back when
/// it saves: names, features and the message itself change while an editor is open, and an edit
/// saved as THIS editor was given it must still send nothing and keep its mentions.
pub(super) struct Prefill {
    /// The id the editor gives back; from a counter of the whole process (see [`next_offer`]),
    /// so no other source and no earlier run of the engine made the same one.
    id: u64,
    conv: ConversationId,
    message: MessageId,
    /// The text the offer was made from; the labels were written from it.
    original: Text,
    markdown: String,
    /// The names the labels were written with, a table.
    names: NameMap,
    /// What the chat carried when the offer was written: the Markdown is read back with it.
    allow: Allow,
    /// The offer lost a spoiler the person cannot see ([`markdown_keep::hides_lost`]).
    hidden_lost: bool,
}

/// How many offers are remembered in all; the oldest goes first.
const PREFILLS: usize = 8;

/// The id of the next offer. One counter for the whole process: every chat has a source of its
/// own and a new one when its last subscriber has gone, and an editor of the old one may still
/// give its id back. The first id comes from the clock, `(unix seconds << 20) + 1`, so a restart
/// of the engine does not reuse one either (unless over a million offers were made per second),
/// and ids stay below 2^53, what a JavaScript number holds exactly, until the year 2242.
pub(super) fn next_offer() -> u64 {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: OnceLock<AtomicU64> = OnceLock::new();
    NEXT.get_or_init(|| {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        AtomicU64::new((seconds << 20) + 1)
    })
    .fetch_add(1, Ordering::Relaxed)
}

impl CoreSource {
    /// What the chat `id` takes of formatting; a chat whose features are not known yet takes
    /// none (the text goes as typed).
    pub(super) fn allow_of(&self, id: ConversationId) -> Allow {
        let features = self
            .detail
            .as_ref()
            .filter(|d| d.row.id == id)
            .map(|d| d.features.clone())
            .or_else(|| self.seed_detail(id).map(|d| d.features));
        features.as_ref().map_or(Allow::NONE, Allow::of)
    }

    /// Sends a text that is already made (what [`UiSource::send_text`] does after it has
    /// normalised the composer's string).
    pub fn send_prepared(
        &mut self,
        id: ConversationId,
        text: Text,
        reply_to: Option<MessageId>,
    ) -> Result<Option<MessageId>, SourceError> {
        if self.typing_sent.is_some_and(|(c, _)| c == id) {
            self.typing_sent = None;
            self.send(UiCommand::SetTyping {
                conv: id,
                on: false,
            });
        }
        if self.drafts.remove(&id).is_some() {
            self.send(UiCommand::SaveDraft {
                conv: id,
                draft: None,
            });
        }
        let raw = text.body.clone();
        if !self.send(UiCommand::SendText {
            conv: id,
            text,
            reply_to,
        }) {
            return Err(SourceError::Unavailable);
        }
        let after =
            (self.open == Some(id) && self.window.loaded && !self.window.has_newer).then(|| {
                self.window
                    .rows
                    .iter()
                    .map(|r| r.id)
                    .max()
                    .unwrap_or(MessageId(0))
            });
        self.last_sent = Some(LastSent {
            conv: id,
            text: raw,
            reply: reply_to,
            after,
        });
        self.notice.clear();
        self.answered(id);
        Ok(None)
    }

    /// Sends Markdown: its bold, italic, strike, code, spoilers and links go as ranges where
    /// the chat takes them ([`markdown_in::parse`]); the rest stays as typed.
    pub fn send_markdown(
        &mut self,
        id: ConversationId,
        markdown: &str,
        reply_to: Option<MessageId>,
    ) -> Result<Option<MessageId>, SourceError> {
        let text = markdown_in::parse(markdown, self.allow_of(id)).ok_or(SourceError::Empty)?;
        self.send_prepared(id, text, reply_to)
    }

    /// Sends files with a caption that is already made (what [`UiSource::send_files`] does
    /// after it has normalised the composer's string).
    pub(super) fn send_files_with(
        &mut self,
        id: ConversationId,
        paths: Vec<std::path::PathBuf>,
        as_file: Vec<bool>,
        with_location: Vec<bool>,
        caption: Option<Text>,
        reply_to: Option<MessageId>,
    ) -> Result<u64, SourceError> {
        if paths.is_empty() {
            return Err(SourceError::Empty);
        }
        let id = self.survivor(id);
        if self.typing_sent.is_some_and(|(c, _)| c == id) {
            self.typing_sent = None;
            self.send(UiCommand::SetTyping {
                conv: id,
                on: false,
            });
        }
        if self.drafts.remove(&id).is_some() {
            self.send(UiCommand::SaveDraft {
                conv: id,
                draft: None,
            });
        }
        let Some(request) =
            self.send_files_request(id, paths, as_file, with_location, caption, reply_to)
        else {
            return Err(SourceError::Unavailable);
        };
        self.notice.clear();
        self.answered(id);
        Ok(request.0)
    }

    /// Sends files whose caption is Markdown: read as [`Self::send_markdown`] reads a text
    /// (an empty one sends the files without a caption). The Qt composer never calls this;
    /// it goes through [`UiSource::send_files`] and plain text.
    pub fn send_files_markdown(
        &mut self,
        id: ConversationId,
        paths: Vec<std::path::PathBuf>,
        as_file: Vec<bool>,
        with_location: Vec<bool>,
        caption_markdown: &str,
        reply_to: Option<MessageId>,
    ) -> Result<u64, SourceError> {
        let id = self.survivor(id);
        let caption = markdown_in::parse(caption_markdown, self.allow_of(id));
        self.send_files_with(id, paths, as_file, with_location, caption, reply_to)
    }

    /// The length in bytes of the body `markdown` becomes in chat `id` (what a send carries:
    /// the markers are gone). The rule "longer than one message" (`max_text_bytes`) is
    /// applied to this, not to what was typed. 0 for a text with nothing to send.
    pub fn markdown_body_len(&self, id: ConversationId, markdown: &str) -> usize {
        let id = self.survivor(id);
        markdown_in::parse(markdown, self.allow_of(id)).map_or(0, |t| t.body.len())
    }

    /// What an edit of `message` starts from, as Markdown (mentions as `@Name`).
    pub fn edit_target_markdown(
        &self,
        conv: ConversationId,
        message: MessageId,
    ) -> Option<EditTarget> {
        let (original, caption) = self.edit_source(conv, message)?;
        let allow = self.allow_of(conv);
        // The names as they are now, of the people the text mentions.
        let mut names = NameMap::new();
        for r in original.shown_mentions() {
            if let kourier_model::RangeKind::Mention(user) = &r.kind {
                let name = self.names.display_name(user);
                names.insert(user.clone(), name);
            }
        }
        let text = markdown_in::to_markdown(original, &names, allow)
            .trim_end()
            .to_owned();
        let hidden_lost = markdown_keep::hides_lost(original, &text, &names, allow);
        let offer = next_offer();
        let mut prefills = self.prefills.borrow_mut();
        while prefills.len() >= PREFILLS {
            prefills.pop_front();
        }
        prefills.push_back(Prefill {
            id: offer,
            conv,
            message,
            original: original.clone(),
            markdown: text.clone(),
            names,
            allow,
            hidden_lost,
        });
        Some(EditTarget {
            message,
            text,
            caption,
            offer,
        })
    }

    /// Whether the offer `offer` ([`Self::edit_target_markdown`]) lost a spoiler: hidden text
    /// the composer cannot show. A save keeps it where the text around it is unchanged
    /// ([`markdown_keep::with_lost_ranges_of`]). False for an offer this source does not hold.
    pub fn offer_hides_lost(&self, offer: u64) -> bool {
        self.prefills
            .borrow()
            .iter()
            .any(|p| p.id == offer && p.hidden_lost)
    }

    /// Replaces the text (or caption) of an own message with Markdown. `offer` is the id
    /// `edit_target_markdown` gave this editor. With an offer of this message, saving its
    /// Markdown as it was offered sends nothing, whatever changed since (a remote edit, the
    /// features, the names): the person did not change what this editor was given. Otherwise
    /// the mentions whose `@Name` is still there stay mentions, by the names of that offer,
    /// whatever the features are now. Without one (an older client, an offer the cap pushed out,
    /// an unknown id, one of another message) nothing is sent when the Markdown is what would be
    /// offered now, and the names are the current ones. Before the mentions, the ranges the
    /// Markdown it was given could not say are put back where the text they cover is unchanged
    /// ([`markdown_keep::with_lost_ranges_of`], against that offer, or without one against
    /// what would be offered now): a hidden part beside a letter stays hidden when the person
    /// fixes a typo elsewhere. `Ok(false)`: nothing was sent.
    pub fn edit_markdown(
        &mut self,
        conv: ConversationId,
        message: MessageId,
        markdown: &str,
        offer: Option<u64>,
    ) -> Result<bool, SourceError> {
        let Some((original, caption)) = self.edit_source(conv, message) else {
            return Err(SourceError::CannotSend(
                trc("@info:status", "This message can no longer be edited.").into_owned(),
            ));
        };
        let original = original.clone();
        let allow = self.allow_of(conv);
        // The offer of this editor: its id and the same message.
        let offered = {
            let prefills = self.prefills.borrow();
            offer
                .and_then(|id| prefills.iter().find(|p| p.id == id))
                .filter(|p| (p.conv, p.message) == (conv, message))
                .map(|p| {
                    (
                        p.markdown.clone(),
                        p.original.clone(),
                        p.names.clone(),
                        p.allow,
                    )
                })
        };
        // Without an offer: what would be offered now.
        let now = offered
            .is_none()
            .then(|| markdown_in::to_markdown(&original, &self.names, allow));
        let given = offered
            .as_ref()
            .map_or(now.as_deref().unwrap_or(""), |o| &o.0);
        // Saved as this editor was given it (or, without an offer, as it would be offered
        // now): nothing to send.
        if markdown.trim_end() == given.trim_end() {
            return Ok(false);
        }
        let typed = markdown_in::parse(markdown, allow);
        if typed.is_none() && !caption {
            return Err(SourceError::Empty);
        }
        // What the prefill lost first, while the typed text still has the `@Name` labels the
        // offer was lined up with; then the mentions, which shorten each label to one U+FFFC.
        let new = typed
            .map(|t| match &offered {
                Some((md, from, names, then)) => {
                    let kept = markdown_keep::with_lost_ranges_of(t, from, md, names, *then);
                    markdown_in::with_mentions_of(kept, from, names)
                }
                None => {
                    let kept =
                        markdown_keep::with_lost_ranges_of(t, &original, given, &self.names, allow);
                    markdown_in::with_mentions_of(kept, &original, &self.names)
                }
            })
            .unwrap_or_default();
        if markdown_in::same_text(&new, &original) {
            return Ok(false);
        }
        if !self.send(UiCommand::EditMessage { message, text: new }) {
            return Err(SourceError::Unavailable);
        }
        self.notice.clear();
        Ok(true)
    }
}
