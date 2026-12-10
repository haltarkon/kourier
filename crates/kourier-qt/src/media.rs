//! The Qt half of the `image://kourier/…` image provider (§8.6; the C++ half is
//! `cpp/imageprovider.cpp`). The provider's worker threads call [`read`] with the URL's id
//! (`att/12?v=3`, `thumb/12?v=3`, `blurhash/12?v=3`, `avatar/5?v=0&r=8`) and the requested size.
//!
//! What a request means and where its bytes come from is Qt-free and lives below the seam in
//! [`kourier_app::picture`] (`Codec::sniff`, `MediaStore`, `Request`, `resolve`); this file only
//! frames an [`Image`] for the C++ side ([`into_payload`]), holds the provider's global store and
//! keeps the bookkeeping of plaintext copies for `AnimatedImage` ([`note_copy`]). The bytes come
//! from other people, so Qt never chooses the decoder: the C++ side gives Qt exactly the codec
//! [`Codec::sniff`] named, and `AnimatedImage` only gets copies sniffed as GIF or WebP (§8.6).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use kourier_app::picture::{Codec, Image, MediaStore, resolve, sniff_file};

/// Payload format byte: nothing to show (the request fails).
pub const FORMAT_NONE: u8 = 0;
/// Payload format byte: encoded image bytes for `QImageReader`.
pub const FORMAT_ENCODED: u8 = 1;
/// Payload format byte: `width` × `height` RGBA8888 pixels.
pub const FORMAT_RGBA: u8 = 2;
/// Payload flag: crop to a square with rounded corners of the header's radius (avatars).
pub const FLAG_CORNER: u8 = 1;
/// Bytes before the data of an encoded image: format, flags, codec ([`Codec`] as `u8`), the
/// corner radius (`u16`, little endian; 0 without [`FLAG_CORNER`]).
pub const ENCODED_HEADER: usize = 5;

/// What the plaintext copies handed out by the core really are, by content, with the number of
/// `MediaOpened` events not delivered yet (two views of one attachment share a file): written
/// by the event pump (off the Qt thread) before the UI hears of a copy, taken when the event is
/// delivered.
static COPIES: Mutex<Option<HashMap<PathBuf, (Codec, u32)>>> = Mutex::new(None);

/// Records what the plaintext copy at `path` is (blocking: reads its first bytes). The event
/// pump calls it once for every `MediaOpened` before forwarding it. Copies that are no picture
/// of a known format are not noted.
pub fn note_copy(path: &Path) {
    let Some(codec) = sniff_file(path) else {
        return;
    };
    let mut copies = COPIES.lock().unwrap_or_else(PoisonError::into_inner);
    let entry = copies
        .get_or_insert_with(HashMap::new)
        .entry(path.to_owned())
        .or_insert((codec, 0));
    entry.1 += 1;
}

/// Takes what [`note_copy`] found for one `MediaOpened` of the copy at `path` (`None`: no
/// picture, so nothing the UI may hand to `AnimatedImage`).
pub fn take_copy(path: &Path) -> Option<Codec> {
    let mut copies = COPIES.lock().unwrap_or_else(PoisonError::into_inner);
    let map = copies.as_mut()?;
    let (codec, left) = map.get_mut(path)?;
    let codec = *codec;
    *left -= 1;
    if *left == 0 {
        map.remove(path);
    }
    Some(codec)
}

/// The header + payload the C++ provider decodes (see `cpp/imageprovider.h`).
pub fn into_payload(image: Image) -> Vec<u8> {
    match image {
        Image::None => vec![FORMAT_NONE, 0],
        Image::Encoded {
            bytes,
            codec,
            corner,
        } => {
            let mut out = Vec::with_capacity(bytes.len() + ENCODED_HEADER);
            out.push(FORMAT_ENCODED);
            out.push(if corner.is_some() { FLAG_CORNER } else { 0 });
            out.push(codec as u8);
            out.extend_from_slice(&corner.unwrap_or(0).to_le_bytes());
            out.extend_from_slice(&bytes);
            out
        }
        Image::Rgba {
            width,
            height,
            pixels,
        } => {
            let mut out = Vec::with_capacity(pixels.len() + 10);
            out.extend_from_slice(&[FORMAT_RGBA, 0]);
            out.extend_from_slice(&width.to_le_bytes());
            out.extend_from_slice(&height.to_le_bytes());
            out.extend_from_slice(&pixels);
            out
        }
    }
}

static STORE: RwLock<Option<Arc<dyn MediaStore>>> = RwLock::new(None);

/// Sets the store the provider reads from (the running app); `None` detaches it.
pub fn set_store(store: Option<Arc<dyn MediaStore>>) {
    *STORE.write().unwrap_or_else(PoisonError::into_inner) = store;
}

/// The provider's reader (`MediaReader` in `cpp/imageprovider.h`): called on its worker threads.
/// A panic while reading (untrusted media) fails the request instead of unwinding into C++,
/// where cxx would abort the whole app.
pub fn read(id: &str, width: i32, height: i32) -> Vec<u8> {
    let store = STORE.read().unwrap_or_else(PoisonError::into_inner).clone();
    let Some(store) = store else {
        return into_payload(Image::None);
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        into_payload(resolve(store.as_ref(), id, width, height))
    }))
    .unwrap_or_else(|_| {
        tracing::error!("reading media for the image provider panicked");
        into_payload(Image::None)
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use kourier_app::facade::{MediaBlob, MediaEntry};
    use kourier_app::picture::{CIRCLE, ReadError};
    use kourier_model::{AccountId, AttachmentId, AttachmentKind, AttachmentState, BlobKey};
    use zeroize::Zeroizing;

    use super::*;

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    const EPS: &[u8] = b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 10 10\nshowpage\n";

    /// A file's bytes: `magic`, then `tag`.
    fn file(magic: &[u8], tag: &str) -> Vec<u8> {
        [magic, tag.as_bytes()].concat()
    }

    /// A store with one PNG attachment (id 1) and one avatar (handle 5).
    struct Fake;

    impl MediaStore for Fake {
        fn entry(&self, attachment: AttachmentId) -> Result<Option<MediaEntry>, ReadError> {
            Ok((attachment == AttachmentId(1)).then(|| MediaEntry {
                preview: None,
                attachment,
                account: AccountId(1),
                kind: AttachmentKind::Image,
                mime: Some("image/png".into()),
                state: AttachmentState::Local,
                file: Some(MediaBlob {
                    path: PathBuf::from("/blobs/x"),
                    key: BlobKey::new([1; 32]),
                    mime: Some("image/png".into()),
                }),
                thumb: None,
                blurhash: None,
                dims: Some((640, 480)),
            }))
        }

        fn read(&self, _: &MediaBlob) -> Result<Zeroizing<Vec<u8>>, ReadError> {
            Ok(Zeroizing::new(file(PNG, "full")))
        }

        fn blurhash(&self, _: &str, w: u32, h: u32) -> Option<Vec<u8>> {
            Some(vec![7; (w * h * 4) as usize])
        }

        fn avatar(&self, handle: u64) -> Result<Zeroizing<Vec<u8>>, ReadError> {
            match handle {
                5 => Ok(Zeroizing::new(file(PNG, "avatar"))),
                _ => Err(ReadError::Missing),
            }
        }
    }

    #[test]
    fn the_payload_is_framed_for_the_cpp_decoder() {
        // An avatar's radius is in the header, little endian, after the flag that says it counts.
        let payload = into_payload(resolve(&Fake, "avatar/5?r=300", 40, 40));
        assert_eq!(
            payload[..ENCODED_HEADER],
            [FORMAT_ENCODED, FLAG_CORNER, Codec::Png as u8, 44, 1]
        );
        let circle = into_payload(resolve(&Fake, "avatar/5", 40, 40));
        assert_eq!(circle[3..5], CIRCLE.to_le_bytes());
        let plain = into_payload(resolve(&Fake, "att/1", 0, 0));
        assert_eq!(
            plain[..ENCODED_HEADER],
            [FORMAT_ENCODED, 0, Codec::Png as u8, 0, 0]
        );
        // A placeholder is raw pixels.
        let pixels = into_payload(Image::Rgba {
            width: 8,
            height: 8,
            pixels: vec![0; 8 * 8 * 4],
        });
        assert_eq!(pixels[0], FORMAT_RGBA);
        assert_eq!(&pixels[2..6], &8u32.to_le_bytes());
        assert_eq!(pixels.len(), 10 + 8 * 8 * 4);
        assert_eq!(into_payload(Image::None), vec![FORMAT_NONE, 0]);
    }

    #[test]
    fn plaintext_copies_are_noted_by_content_for_animated_image() {
        let dir = std::env::temp_dir().join(format!("kourier-qt-copies-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // A GIF and a WebP may be played; a picture of another format is noted as what it is.
        let gif = dir.join("a.webp");
        std::fs::write(&gif, b"GIF89a\x01\x00\x01\x00").unwrap();
        let png = dir.join("b.gif");
        std::fs::write(&png, file(PNG, "still")).unwrap();
        // PostScript named like a GIF (the name follows the sender's MIME type): not noted.
        let eps = dir.join("c.gif");
        std::fs::write(&eps, EPS).unwrap();
        for path in [&gif, &png, &eps, &dir.join("missing.gif")] {
            note_copy(path);
        }
        // Two views opened the same copy: each `MediaOpened` is noted and taken once.
        note_copy(&gif);
        assert_eq!(take_copy(&gif), Some(Codec::Gif));
        assert_eq!(take_copy(&gif), Some(Codec::Gif));
        assert_eq!(take_copy(&gif), None, "each note is taken once");
        assert_eq!(take_copy(&png).map(Codec::animates), Some(false));
        assert_eq!(take_copy(&eps), None);
        assert_eq!(take_copy(&dir.join("missing.gif")), None);
        assert_eq!(sniff_file(&gif), Some(Codec::Gif));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_reader_without_an_app_answers_nothing() {
        set_store(None);
        assert_eq!(read("thumb/1", 10, 10), vec![FORMAT_NONE, 0]);
        let store: Arc<dyn MediaStore> = Arc::new(Fake);
        set_store(Some(store));
        let payload = read("att/1", 0, 0);
        assert_eq!(
            payload[..ENCODED_HEADER],
            [FORMAT_ENCODED, 0, Codec::Png as u8, 0, 0]
        );
        assert_eq!(payload[ENCODED_HEADER..], file(PNG, "full"));
        // A store that panics fails the request; nothing unwinds into C++.
        struct Panics;
        impl MediaStore for Panics {
            fn entry(&self, _: AttachmentId) -> Result<Option<MediaEntry>, ReadError> {
                panic!("broken store")
            }
            fn read(&self, _: &MediaBlob) -> Result<Zeroizing<Vec<u8>>, ReadError> {
                Err(ReadError::Failed)
            }
            fn blurhash(&self, _: &str, _: u32, _: u32) -> Option<Vec<u8>> {
                None
            }
            fn avatar(&self, _: u64) -> Result<Zeroizing<Vec<u8>>, ReadError> {
                Err(ReadError::Missing)
            }
        }
        set_store(Some(Arc::new(Panics)));
        assert_eq!(read("thumb/1", 10, 10), vec![FORMAT_NONE, 0]);
        set_store(None);
    }
}
