//! View-model rows → wire DTOs (the view model's rows carry no serde, §8.10), and the view
//! model's `ListOp`s → wire diffs that carry their rows.

use kourier_model::ConvKind;
use kourier_viewmodel::diff::{self, ListOp, RoleSet};
use kourier_viewmodel::{
    AccountRow, Block, ChatHeader, ConversationRow, LoginView, MessageRow, NetworkChoice, RowKey,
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

/// A network the client may link on.
pub fn link_network(n: &NetworkChoice) -> dto::LinkNetwork {
    dto::LinkNetwork {
        network: n.kind.as_str().to_owned(),
        name: n.name.clone(),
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

fn blocks(blocks: &[Block]) -> Vec<dto::Block> {
    let mut out = Vec::new();
    for b in blocks {
        match b {
            Block::Text(rt) => out.extend(html::text_blocks(rt)),
            Block::Quote(q) => out.push(dto::Block::Quote {
                author: q.author.clone(),
                text: q.text.clone(),
            }),
            Block::Image(img) => out.push(dto::Block::Attachment {
                label: img.label.clone(),
                detail: String::new(),
            }),
            Block::Album(a) => out.push(dto::Block::Attachment {
                label: a.items.first().map(|i| i.label.clone()).unwrap_or_default(),
                detail: a.items.len().to_string(),
            }),
            Block::File(f) => out.push(dto::Block::Attachment {
                label: f.name.clone(),
                detail: f.detail.clone(),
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
