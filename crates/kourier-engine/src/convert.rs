//! View-model rows → wire DTOs (the view model's rows carry no serde, §8.10), and the view
//! model's `ListOp`s → wire diffs that carry their rows.

use kourier_app::facade::ChatMediaItem;
use kourier_model::{AttachmentKind, ConvKind};
use kourier_viewmodel::diff::{self, ListOp, RoleSet};
use kourier_viewmodel::i18n::trc;
use kourier_viewmodel::timeline::{FileBlock, ImageBlock, MediaState, UploadView};
use kourier_viewmodel::{
    AccountRow, Block, ChatHeader, ConversationRow, LoginView, MessageRow, NetworkChoice, RiskView,
    RowKey,
};
use kourier_wire::dto;

use crate::html;

/// The prefix of the view model's avatar URLs (the Qt image provider's scheme).
const AVATAR_URL: &str = "image://kourier/";

/// A row's avatar key: the URL without the provider's prefix (`avatar/<handle>?v=<rev>`).
pub fn avatar_key(url: &str) -> Option<String> {
    url.strip_prefix(AVATAR_URL)
        .filter(|k| k.starts_with("avatar/"))
        .map(str::to_owned)
}

/// The handle of an avatar key (`avatar/<handle>?v=<rev>`).
pub fn avatar_handle(key: &str) -> Option<u64> {
    key.strip_prefix("avatar/")?.split('?').next()?.parse().ok()
}

/// A network the client may link on, as its row shows it. `n.on` is already the PREFERENCE's
/// (the hub's `preferred`: an experimental network counts as on only while the profile's
/// `networks-on` names it), and `wanted` says whether it names it: an experimental network that
/// is not wanted shows its `off_description` ("Off · experimental"), as the Qt welcome page does.
pub fn link_network(n: &NetworkChoice, wanted: bool) -> dto::LinkNetwork {
    dto::LinkNetwork {
        network: n.kind.as_str().to_owned(),
        name: n.name.clone(),
        on: n.on,
        experimental: n.experimental,
        asks_first: n.asks_first,
        description: if n.experimental && !wanted {
            n.off_description.clone()
        } else {
            n.description.clone()
        },
    }
}

/// The warning before a link of a network that asks first, as a link page of the kind `risk`
/// (step `risk`): the fields of every other kind stay empty. Plain text only.
pub fn risk_view(r: &RiskView, network: kourier_model::NetworkKind) -> dto::LoginView {
    dto::LoginView {
        kind: "risk".to_owned(),
        step: "risk".to_owned(),
        network: network.as_str().to_owned(),
        title: r.title.clone(),
        hint: String::new(),
        steps: Vec::new(),
        explain: String::new(),
        qr: String::new(),
        rotates: false,
        code: String::new(),
        emoji: Vec::new(),
        fields: Vec::new(),
        progress: 0.0,
        error: String::new(),
        retry: false,
        leave: String::new(),
        other_flow: String::new(),
        other_flow_label: String::new(),
        paragraphs: r.paragraphs.clone(),
        confirm: r.confirm.clone(),
        accept: r.accept.clone(),
        cancel: r.cancel.clone(),
        accept_hint: r.accept_hint.clone(),
        restart_note: r.restart_note.clone(),
    }
}

/// The link page. `qr` and `code` are secrets: they go to the client and nowhere else.
pub fn login_view(v: &LoginView, network: kourier_model::NetworkKind) -> dto::LoginView {
    dto::LoginView {
        kind: v.kind.as_str().to_owned(),
        step: v.step_id.clone(),
        network: network.as_str().to_owned(),
        title: v.title.clone(),
        hint: v.hint.clone(),
        steps: v.steps.clone(),
        explain: v.explain.clone(),
        qr: v.qr.clone(),
        rotates: v.rotates,
        code: v.code.clone(),
        emoji: v
            .emoji
            .iter()
            .map(|e| dto::LoginEmoji {
                glyph: e.glyph.clone(),
                name: e.name.clone(),
            })
            .collect(),
        fields: v
            .fields
            .iter()
            .map(|f| dto::LoginField {
                id: f.id.clone(),
                label: f.label.clone(),
                kind: f.kind.clone(),
                value: f.value.clone(),
                required: f.required,
                note: f.note.clone(),
            })
            .collect(),
        progress: v.progress,
        error: v.error.clone(),
        retry: v.retry,
        leave: v.leave.clone(),
        other_flow: v.other_flow.clone(),
        other_flow_label: v.other_flow_label.clone(),
        paragraphs: Vec::new(),
        confirm: String::new(),
        accept: String::new(),
        cancel: String::new(),
        accept_hint: String::new(),
        restart_note: String::new(),
    }
}

/// What picture bytes are, by their first bytes; `None` for anything else (never handed on).
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else {
        None
    }
}

/// An account.
pub fn account(a: &AccountRow) -> dto::Account {
    dto::Account {
        id: a.id.0,
        name: a.name.clone(),
        network: a.network.as_str().to_owned(),
        network_name: a.network_name.clone(),
        tint: a.tint.clone(),
        status: a.status.as_str().to_owned(),
        status_label: a.status_label.clone(),
        unread: a.unread,
        avatar: avatar_key(&a.avatar_url),
    }
}

/// A chat-list row.
pub fn chat_row(c: &ConversationRow) -> dto::ChatRow {
    let typing = !c.typing.is_empty();
    dto::ChatRow {
        id: c.id.0,
        account: c.account.0,
        network: c.network.as_str().to_owned(),
        group: c.kind != ConvKind::Direct,
        is_self: c.is_self,
        title: c.title.clone(),
        avatar: avatar_key(&c.avatar_url),
        preview_author: if typing {
            String::new()
        } else {
            c.preview_author.clone()
        },
        preview: if typing {
            c.typing.clone()
        } else {
            c.preview.clone()
        },
        typing,
        time_label: c.time_label.clone(),
        last_activity: c.last_activity,
        unread: c.unread,
        mentions: c.mentions,
        marked_unread: c.marked_unread,
        muted: c.muted,
        pinned: c.pinned_order.is_some(),
        tint: c.tint.clone(),
    }
}

/// A chat's header.
pub fn header(h: &ChatHeader) -> dto::ChatHeader {
    dto::ChatHeader {
        id: h.id.0,
        account: h.account.0,
        title: h.title.clone(),
        subtitle: h.subtitle.clone(),
        typing: h.typing,
        avatar: avatar_key(&h.avatar_url),
        group: h.is_group,
        is_self: h.is_self,
        muted: h.muted,
        cannot_send: h.cannot_send.clone(),
        tint: h.tint.clone(),
    }
}

/// A row's diff identity.
pub fn row_key(k: &RowKey) -> String {
    match k {
        RowKey::Message(id) => format!("m{}", id.0),
        RowKey::Date(day) => format!("d{day}"),
        RowKey::Unread => "unread".into(),
        RowKey::Loading => "loading".into(),
    }
}

fn receipt(r: kourier_viewmodel::Receipt) -> dto::Receipt {
    use kourier_viewmodel::Receipt as R;
    match r {
        R::None => dto::Receipt::None,
        R::Pending => dto::Receipt::Pending,
        R::Sent => dto::Receipt::Sent,
        R::Delivered => dto::Receipt::Delivered,
        R::Read => dto::Receipt::Read,
        R::Failed => dto::Receipt::Failed,
    }
}

fn kind(k: kourier_viewmodel::RowKind) -> dto::RowKind {
    use kourier_viewmodel::RowKind as K;
    match k {
        K::Message => dto::RowKind::Message,
        K::DateHeader => dto::RowKind::Date,
        K::UnreadMarker => dto::RowKind::Unread,
        K::System => dto::RowKind::System,
        K::Loading => dto::RowKind::Loading,
    }
}

/// The blocks `convert` makes of a message text, or one note when it panics: a text the reader
/// cannot take apart costs that row its text, never the engine (the hub runs on the main thread,
/// and a panic there would end every window's engine and come back at each start on the same
/// row). The panic hook logs the place only, never the text.
fn text_or_note(convert: impl FnOnce() -> Vec<dto::Block>) -> Vec<dto::Block> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(convert)).unwrap_or_else(|_| {
        vec![dto::Block::Note {
            text: trc(
                "@info:status a message text the editor cannot show",
                "This message could not be shown.",
            )
            .into_owned(),
        }]
    })
}

/// The ring of an own attachment on its way.
fn upload(u: &UploadView) -> dto::Upload {
    dto::Upload {
        share: u.share,
        label: u.label.clone(),
        cancel: u.cancel,
    }
}

/// The revision key of a block: the `v` of its picture URLs (`image://kourier/thumb/<id>?v=<rev>`,
/// the view model's own `media::revision`); empty while the block has no URL to ask for.
fn rev_of(urls: [&str; 3]) -> String {
    urls.iter()
        .filter_map(|u| u.split_once("?v="))
        .map(|(_, v)| v.to_owned())
        .next()
        .unwrap_or_default()
}

/// A picture, GIF, sticker or video; `None` without a core attachment.
fn image_item(img: &ImageBlock) -> Option<dto::ImageItem> {
    let id = img.attachment?;
    let kind = match img.kind {
        AttachmentKind::Gif => "gif",
        AttachmentKind::Video => "video",
        // A 3D model's still is a picture too.
        _ => "image",
    };
    Some(dto::ImageItem {
        media: dto::MediaRef {
            attachment: id.0,
            rev: rev_of([&img.url, &img.full_url, &img.placeholder_url]),
            thumb: !img.url.is_empty(),
            full: !img.full_url.is_empty(),
            blurhash: !img.placeholder_url.is_empty(),
        },
        kind: kind.to_owned(),
        width: img.width,
        height: img.height,
        animated: img.animated,
        sticker: img.sticker,
        clip: img.kind == AttachmentKind::Video,
        stated_media: img.media,
        label: img.label.clone(),
        state: img.state.as_str().to_owned(),
        note: img.state.note(),
        short_note: img.state.short_note(),
        progress: img.progress,
        ask: img.ask,
        save: img.save,
        upload: img.upload.as_ref().map(upload),
    })
}

/// An album's tile: the picture, or a stand-in (attachment 0, `nofile`, nothing to ask for) for
/// one without a core attachment, so the album's rows keep pointing at the right tiles.
fn album_tile(img: &ImageBlock) -> dto::ImageItem {
    image_item(img).unwrap_or_else(|| dto::ImageItem {
        media: dto::MediaRef {
            attachment: 0,
            rev: String::new(),
            thumb: false,
            full: false,
            blurhash: false,
        },
        kind: "image".to_owned(),
        width: img.width,
        height: img.height,
        animated: false,
        sticker: false,
        clip: false,
        stated_media: false,
        label: img.label.clone(),
        state: "nofile".to_owned(),
        note: String::new(),
        short_note: String::new(),
        progress: 0.0,
        ask: false,
        save: false,
        upload: None,
    })
}

/// A file, audio file or voice note; `None` without a core attachment.
fn file_item(f: &FileBlock) -> Option<dto::FileItem> {
    let id = f.attachment?;
    Some(dto::FileItem {
        attachment: id.0,
        kind: match f.kind {
            AttachmentKind::Voice => "voice",
            AttachmentKind::Audio => "audio",
            _ => "file",
        }
        .to_owned(),
        stated_media: f.media,
        name: f.name.clone(),
        detail: f.detail.clone(),
        icon: f.icon.clone(),
        voice: f.voice,
        state: f.state.as_str().to_owned(),
        note: f.state.note(),
        short_note: f.state.short_note(),
        progress: f.progress,
        ask: f.ask,
        save: f.save,
        upload: f.upload.as_ref().map(upload),
    })
}

/// The kind a gallery entry names.
pub fn attachment_kind(k: AttachmentKind) -> &'static str {
    match k {
        AttachmentKind::Image => "image",
        AttachmentKind::Video => "video",
        AttachmentKind::Audio => "audio",
        AttachmentKind::Voice => "voice",
        AttachmentKind::Gif => "gif",
        AttachmentKind::File => "file",
    }
}

/// One attachment of a gallery page; `None` for one without an id.
pub fn chat_media_entry(i: &ChatMediaItem) -> Option<dto::ChatMediaEntry> {
    let att = &i.attachment;
    let (width, height) = att.dims.unwrap_or((0, 0));
    Some(dto::ChatMediaEntry {
        message: i.message.0,
        sort_key: i.sort_key,
        idx: i.idx,
        attachment: att.id?.0,
        kind: attachment_kind(att.kind).to_owned(),
        mime: att.mime.clone(),
        width,
        height,
        state: MediaState::from_attachment(att.state).0.as_str().to_owned(),
        save: i.save,
        rev: kourier_viewmodel::media::revision(att).to_string(),
    })
}

fn blocks(blocks: &[Block]) -> Vec<dto::Block> {
    let mut out = Vec::new();
    for b in blocks {
        match b {
            Block::Text(rt) => out.extend(text_or_note(|| html::text_blocks(rt))),
            Block::Quote(q) => out.push(dto::Block::Quote {
                author: q.author.clone(),
                text: q.text.clone(),
            }),
            Block::Image(img) => out.push(match image_item(img) {
                Some(item) => dto::Block::Image(item),
                // Only fixture data has a picture without a core attachment: nothing to ask for.
                None => dto::Block::Note {
                    text: img.label.clone(),
                },
            }),
            Block::Album(a) => {
                // Every tile stays: the rows index the tiles, so one without an attachment (fixture
                // data only) is a stand-in that has nothing to ask for.
                let items: Vec<dto::ImageItem> = a.items.iter().map(album_tile).collect();
                out.push(dto::Block::Album {
                    total: u32::try_from(items.len()).unwrap_or(u32::MAX),
                    rows: a
                        .rows
                        .iter()
                        .map(|r| dto::AlbumRow {
                            first: u32::try_from(r.first).unwrap_or(0),
                            count: u32::try_from(r.count).unwrap_or(0),
                            aspect: r.aspect,
                            prefix: r.prefix.clone(),
                        })
                        .collect(),
                    items,
                    more: a.more.as_ref().map(upload),
                });
            }
            Block::File(f) => out.push(match file_item(f) {
                Some(item) => dto::Block::File(item),
                None => dto::Block::Note {
                    text: f.name.clone(),
                },
            }),
            Block::Placeholder(s) => out.push(dto::Block::Note {
                text: s.text.clone(),
            }),
        }
    }
    out
}

/// A timeline row.
pub fn message_row(r: &MessageRow) -> dto::MessageRow {
    dto::MessageRow {
        key: row_key(&r.key),
        kind: kind(r.kind),
        message: match r.key {
            RowKey::Message(id) => Some(id.0),
            _ => None,
        },
        own: r.own,
        author: r.author.clone(),
        author_key: r
            .author_id
            .as_ref()
            .map(|u| u.as_str().to_owned())
            .unwrap_or_default(),
        avatar: avatar_key(&r.avatar_url),
        show_author: r.show_author,
        group_start: r.group_start,
        group_end: r.group_end,
        time_label: r.time_label.clone(),
        sent_at: r.sent_at,
        blocks: blocks(&r.blocks),
        reactions: r
            .reactions
            .iter()
            .map(|c| dto::Reaction {
                emoji: c.emoji.clone(),
                count: c.count,
                mine: c.mine,
            })
            .collect(),
        edited: r.edited,
        deleted: r.deleted,
        receipt: receipt(r.receipt),
        text: r.text.clone(),
        expiry: r.expiry.clone(),
        wait: r.wait.clone(),
        actions: dto::MessageActions {
            reply: r.actions.reply,
            react: r.actions.react,
            edit: r.actions.edit,
            copy: r.actions.copy,
            delete_for_me: r.actions.delete_for_me,
            delete_for_everyone: r.actions.delete_for_everyone,
            take_back: r.actions.take_back,
        },
    }
}

/// The wire ops that turn `old` into `new` (rows matched by `key`); empty when equal.
pub fn list_diff<R, K>(old: &[R], new: &[R], key: impl Fn(&R) -> K) -> Vec<dto::ListDiff<R>>
where
    R: Clone + PartialEq,
    K: Eq + std::hash::Hash + Clone,
{
    if old == new {
        return Vec::new();
    }
    let ops = diff::diff_or_reset(old, new, key, |a, b| {
        if a == b { RoleSet::EMPTY } else { RoleSet::ALL }
    });
    ops.into_iter()
        .map(|op| match op {
            ListOp::Reset => dto::ListDiff::Reset { rows: new.to_vec() },
            ListOp::Insert { at, n } => dto::ListDiff::Insert {
                at: at as u32,
                rows: new[at..at + n].to_vec(),
            },
            ListOp::Remove { at, n } => dto::ListDiff::Remove {
                at: at as u32,
                n: n as u32,
            },
            ListOp::Move { from, to } => dto::ListDiff::Move {
                from: from as u32,
                to: to as u32,
            },
            ListOp::Change { at, .. } => dto::ListDiff::Change {
                at: at as u32,
                row: new[at].clone(),
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // K1 of the X3 review: one bad text must not end the engine.
    #[test]
    fn a_text_that_panics_becomes_a_note_on_its_row() {
        let blocks = text_or_note(|| panic!("a reader bug"));
        assert!(
            matches!(blocks.as_slice(), [dto::Block::Note { text }] if !text.is_empty()),
            "{blocks:?}"
        );
        // A text that converts is passed on as it came.
        let fine = vec![dto::Block::Note { text: "x".into() }];
        assert_eq!(text_or_note(|| fine.clone()), fine);
    }

    #[test]
    fn an_album_tile_without_an_attachment_keeps_its_place() {
        use kourier_viewmodel::timeline::AlbumBlock;
        let tile = |id: Option<i64>| ImageBlock {
            attachment: id.map(kourier_model::AttachmentId),
            width: 100,
            height: 50,
            ..ImageBlock::default()
        };
        let album = AlbumBlock::new(vec![tile(Some(5)), tile(None), tile(Some(7))]);
        let out = blocks(&[Block::Album(album)]);
        let [
            dto::Block::Album {
                items, rows, total, ..
            },
        ] = out.as_slice()
        else {
            panic!("an album: {out:?}");
        };
        // The three tiles stay, in order: the rows (made over the three) point at the right ones.
        assert_eq!(items.len(), 3);
        assert_eq!(*total, 3);
        assert_eq!(
            items.iter().map(|i| i.media.attachment).collect::<Vec<_>>(),
            [5, 0, 7]
        );
        assert_eq!(items[1].state, "nofile");
        assert!(!items[1].media.thumb && !items[1].media.full && !items[1].ask);
        let covered: u32 = rows.iter().map(|r| r.count).sum();
        assert_eq!(covered, 3);
    }

    #[test]
    fn avatar_keys_round_trip_to_their_handle() {
        let key = avatar_key("image://kourier/avatar/42?v=3").unwrap();
        assert_eq!(key, "avatar/42?v=3");
        assert_eq!(avatar_handle(&key), Some(42));
        assert_eq!(avatar_key(""), None);
        assert_eq!(avatar_key("image://kourier/att/1"), None);
        assert_eq!(avatar_handle("avatar/x"), None);
    }

    #[test]
    fn only_known_pictures_pass_the_sniff() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(sniff(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(sniff(b"GIF89a.."), Some("image/gif"));
        assert_eq!(sniff(b"<svg xmlns="), None);
        assert_eq!(sniff(b"%!PS"), None);
    }

    #[test]
    fn applied_diffs_give_the_new_list() {
        let cases: [(&[u32], &[u32]); 6] = [
            (&[1, 2, 3], &[1, 2, 3, 4]),
            (&[1, 2, 3, 4, 5, 6], &[2, 3, 4, 5, 6]),
            (&[1, 2, 3, 4, 5, 6, 7], &[7, 1, 2, 3, 4, 5, 6]),
            (&[], &[1, 2]),
            (&[1, 2], &[]),
            (&[1, 2, 3, 4, 5, 6, 7, 8], &[1, 2, 9, 4, 5, 7, 6, 8]),
        ];
        for (old, new) in cases {
            let old: Vec<(u32, u32)> = old.iter().map(|k| (*k, 0)).collect();
            let mut new: Vec<(u32, u32)> = new.iter().map(|k| (*k, 0)).collect();
            // A kept row whose content changed.
            if let Some(r) = new.iter_mut().find(|r| r.0 == 4) {
                r.1 = 1;
            }
            let ops = list_diff(&old, &new, |r| r.0);
            let mut got = old.clone();
            for op in &ops {
                op.apply(&mut got);
            }
            assert_eq!(got, new, "{old:?} -> {new:?}: {ops:?}");
        }
        assert!(list_diff(&[(1, 0)], &[(1, 0)], |r: &(u32, u32)| r.0).is_empty());
    }
}
