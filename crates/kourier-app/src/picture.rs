//! The Qt-free half of the picture reader (§8.6, §8.10): which format a file's bytes are
//! ([`Codec::sniff`], never the sender's MIME type), where a request's bytes come from
//! ([`MediaStore`], the running app or a fake), how a request id (`att/12?v=3`, `thumb/12`,
//! `blurhash/12`, `avatar/5?v=0&r=8`) is parsed ([`Request`]) and what it yields ([`resolve`]:
//! the file or its thumbnail, else a blurhash stand-in). Moved here from `kourier-qt` so that
//! every front-end reads pictures by the same rules; `kourier-qt` adds only the C++ framing
//! and the global store of its image provider, the engine its own encoding.
//!
//! An attachment is looked up in the core's media handle table; a miss waits for the core's
//! media read connection (`MediaHandles::resolve_blocking`, allowed on worker threads only,
//! never on a UI thread). Nothing plaintext is written anywhere.
//!
//! The bytes come from other people: a front-end never lets a decoder choose itself by
//! content. [`Codec::sniff`] tells one of a few mainstream raster formats from the first bytes;
//! anything else is not decoded (§9.4).
//!
//! Failures never crash and never block: an attachment that does not decrypt (wrong key,
//! truncated or tampered file), is not downloaded yet or is no picture of a known format gives
//! its blurhash, or a neutral grey tile; an avatar that fails reports [`Image::None`].

use std::collections::HashMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use kourier_model::AttachmentId;
use zeroize::Zeroizing;

use crate::AppHandle;
use crate::facade::{MediaBlob, MediaEntry, MediaVariant};

/// Largest blurhash placeholder side (they are scaled up smoothly in QML).
pub const BLURHASH_MAX: u32 = 32;

/// Side of the neutral tile shown for an attachment that cannot be shown.
const TILE: u32 = 8;

/// A corner radius that is a circle at any size: what an avatar request without `r=` asks for.
pub const CIRCLE: u16 = u16::MAX;

/// A picture format the provider lets Qt decode, told from the file's first bytes (never from
/// the sender's MIME type or file name). The numbers are the payload's codec byte
/// (`cpp/imageprovider.cpp` maps them to Qt's format names).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Codec {
    /// JPEG.
    Jpeg = 1,
    /// PNG (and APNG, shown as a still).
    Png = 2,
    /// GIF.
    Gif = 3,
    /// WebP.
    Webp = 4,
    /// Windows bitmap.
    Bmp = 5,
    /// HEIF/HEIC (decoded where the system has the plugin).
    Heif = 6,
    /// AVIF.
    Avif = 7,
    /// JPEG XL.
    Jxl = 8,
}

impl Codec {
    /// Every codec.
    pub const ALL: [Codec; 8] = [
        Self::Jpeg,
        Self::Png,
        Self::Gif,
        Self::Webp,
        Self::Bmp,
        Self::Heif,
        Self::Avif,
        Self::Jxl,
    ];

    /// The format of `bytes` by its magic number; `None` for everything else (it is not
    /// decoded).
    pub fn sniff(bytes: &[u8]) -> Option<Self> {
        let at = |offset: usize, sig: &[u8]| bytes.get(offset..offset + sig.len()) == Some(sig);
        if at(0, &[0xff, 0xd8, 0xff]) {
            return Some(Self::Jpeg);
        }
        if at(0, &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a]) {
            return Some(Self::Png);
        }
        if at(0, b"GIF87a") || at(0, b"GIF89a") {
            return Some(Self::Gif);
        }
        if at(0, b"RIFF") && at(8, b"WEBP") {
            return Some(Self::Webp);
        }
        // "BM" alone starts plenty of other files: also the zero reserved field and a known
        // DIB header size (BITMAPCOREHEADER … BITMAPV5HEADER).
        if at(0, b"BM")
            && at(6, &[0, 0, 0, 0])
            && bytes
                .get(14..18)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .is_some_and(|dib| matches!(dib, 12 | 16 | 40 | 52 | 56 | 64 | 108 | 124))
        {
            return Some(Self::Bmp);
        }
        // JPEG XL: a bare codestream or its container.
        if at(0, &[0xff, 0x0a])
            || at(
                0,
                &[
                    0, 0, 0, 0x0c, b'J', b'X', b'L', b' ', 0x0d, 0x0a, 0x87, 0x0a,
                ],
            )
        {
            return Some(Self::Jxl);
        }
        // ISO media: the brands of the `ftyp` box (videos and audio have none of these).
        if at(4, b"ftyp") {
            let size = bytes
                .get(..4)
                .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)?;
            let end = size.clamp(16, 256).min(bytes.len());
            // The major brand, then the compatible ones (after the minor version).
            let major = bytes.get(8..12).unwrap_or_default();
            let compatible = bytes
                .get(16..end)
                .map(|b| b.as_chunks::<4>().0)
                .unwrap_or_default();
            let has = |wanted: &[&[u8; 4]]| {
                wanted
                    .iter()
                    .any(|w| major == w.as_slice() || compatible.contains(*w))
            };
            if has(&[b"avif", b"avis"]) {
                return Some(Self::Avif);
            }
            if has(&[
                b"heic", b"heix", b"hevc", b"hevx", b"heim", b"heis", b"mif1", b"msf1",
            ]) {
                return Some(Self::Heif);
            }
        }
        None
    }

    /// Whether `AnimatedImage` may play a file of this format (GIF and WebP only).
    pub fn animates(self) -> bool {
        matches!(self, Self::Gif | Self::Webp)
    }

    /// Stable lower-case name (`gif`, `webp`, …) for QML.
    pub fn name(self) -> &'static str {
        match self {
            Self::Jpeg => "jpeg",
            Self::Png => "png",
            Self::Gif => "gif",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
            Self::Heif => "heif",
            Self::Avif => "avif",
            Self::Jxl => "jxl",
        }
    }
}

/// Most bytes [`Codec::sniff`] looks at.
const SNIFF_BYTES: u64 = 256;

/// The format of the file at `path` by its first bytes (blocking; never on the Qt thread).
pub fn sniff_file(path: &Path) -> Option<Codec> {
    let mut head = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(SNIFF_BYTES)
        .read_to_end(&mut head)
        .ok()?;
    Codec::sniff(&head)
}

/// Why the store could not answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReadError {
    /// No such attachment or avatar.
    #[error("unknown media")]
    Missing,
    /// It exists but could not be read (not downloaded, wrong key, damaged file, core stopped).
    #[error("media unreadable")]
    Failed,
}

/// Where the provider gets media from: the running app, or a fake in tests. Every method may
/// block; they run on the provider's worker threads only.
pub trait MediaStore: Send + Sync {
    /// The handle-table entry of an attachment (a miss is resolved on the media read
    /// connection).
    fn entry(&self, attachment: AttachmentId) -> Result<Option<MediaEntry>, ReadError>;
    /// Decrypts one file of an entry.
    fn read(&self, blob: &MediaBlob) -> Result<Zeroizing<Vec<u8>>, ReadError>;
    /// The first `max` bytes of a file (to sniff its format). The default decrypts the whole
    /// file; the running app reads only the chunks that hold them.
    fn read_head(&self, blob: &MediaBlob, max: usize) -> Result<Zeroizing<Vec<u8>>, ReadError> {
        let mut bytes = self.read(blob)?;
        bytes.truncate(max);
        Ok(bytes)
    }
    /// RGBA pixels of a blurhash at `width` × `height`.
    fn blurhash(&self, hash: &str, width: u32, height: u32) -> Option<Vec<u8>>;
    /// The moving preview of the video in `blob`: width, height and RGBA pixels.
    fn video_strip(&self, _blob: &MediaBlob) -> Option<(u32, u32, Vec<u8>)> {
        None
    }
    /// A frame of a video file of the user's own: width, height and RGBA pixels.
    fn local_video_still(&self, _path: &Path) -> Option<(u32, u32, Vec<u8>)> {
        None
    }
    /// Decrypts an avatar.
    fn avatar(&self, handle: u64) -> Result<Zeroizing<Vec<u8>>, ReadError>;
}

impl MediaStore for AppHandle {
    fn entry(&self, attachment: AttachmentId) -> Result<Option<MediaEntry>, ReadError> {
        let media = self.media();
        if let Some(e) = media.get(attachment) {
            return Ok(Some(e));
        }
        media.resolve_blocking(attachment).map_err(|e| {
            tracing::debug!(error = %e, "a media handle did not resolve");
            ReadError::Failed
        })
    }

    fn read(&self, blob: &MediaBlob) -> Result<Zeroizing<Vec<u8>>, ReadError> {
        self.media().read(blob).map_err(|e| {
            tracing::debug!(error = %e, "an attachment did not decrypt");
            ReadError::Failed
        })
    }

    fn read_head(&self, blob: &MediaBlob, max: usize) -> Result<Zeroizing<Vec<u8>>, ReadError> {
        self.media().read_head(blob, max).map_err(|e| {
            tracing::debug!(error = %e, "an attachment did not decrypt");
            ReadError::Failed
        })
    }

    fn blurhash(&self, hash: &str, width: u32, height: u32) -> Option<Vec<u8>> {
        self.media().placeholder(hash, width, height).ok()
    }

    fn video_strip(&self, blob: &MediaBlob) -> Option<(u32, u32, Vec<u8>)> {
        let strip = self.media().video_strip(blob)?;
        Some((strip.width, strip.height, strip.rgba))
    }

    fn local_video_still(&self, path: &Path) -> Option<(u32, u32, Vec<u8>)> {
        let still = crate::facade::local_video_still(path, CLIP_EDGE)?;
        Some((still.width, still.height, still.rgba))
    }

    fn avatar(&self, handle: u64) -> Result<Zeroizing<Vec<u8>>, ReadError> {
        self.read_avatar(handle).map_err(|e| match e {
            crate::media::MediaError::UnknownHandle => ReadError::Missing,
            other => {
                tracing::debug!(error = %other, "an avatar did not decrypt");
                ReadError::Failed
            }
        })
    }
}

/// The longest edge of the frame of a file waiting to be sent: it is shown as a small square.
const CLIP_EDGE: u32 = 320;

/// The files a front-end asked to show a frame of, by number: a request never holds a path, so
/// it can name no other file.
#[derive(Default)]
struct Clips {
    numbers: HashMap<PathBuf, usize>,
    paths: Vec<PathBuf>,
}

static CLIPS: LazyLock<Mutex<Clips>> = LazyLock::new(Mutex::default);

fn clips() -> MutexGuard<'static, Clips> {
    CLIPS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The request id (`clip/<number>`) for a frame of the video file at `path`, which the user chose
/// to send. The same file keeps its number.
pub fn clip_request(path: &Path) -> String {
    let mut clips = clips();
    let next = clips.paths.len();
    let number = *clips.numbers.entry(path.to_owned()).or_insert(next);
    if number == next {
        clips.paths.push(path.to_owned());
    }
    format!("clip/{number}")
}

/// One parsed request id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// `att/<id>`: the full picture.
    Full(AttachmentId),
    /// `thumb/<id>`: the picture of the timeline: the file when the 400 px thumbnail cannot
    /// cover the size asked for, else the thumbnail (or the file when there is none), see
    /// [`MediaEntry::timeline_blob`].
    Thumb(AttachmentId),
    /// `blurhash/<id>`: the placeholder.
    Blurhash(AttachmentId),
    /// `strip/<id>`: the moving preview of a downloaded video, its pictures side by side
    /// ([`STRIP_FRAMES`](crate::facade::STRIP_FRAMES)). Takes seconds: a worker of its own.
    Strip(AttachmentId),
    /// `clip/<number>`: a frame of a video file waiting to be sent ([`clip_request`]).
    Clip(u64),
    /// `avatar/<handle>[?v=<rev>][&r=<radius>]`: an avatar cut to a square with rounded corners.
    Avatar {
        /// The avatar's handle.
        handle: u64,
        /// The corner radius in pixels of the requested size; half the side or more is a
        /// circle ([`CIRCLE`] without `r=`).
        radius: u16,
    },
}

/// The corner radius of a request's query (`v=3&r=8`): `r=<pixels>`, a circle without it, and
/// `None` for a value that is no number. A number too big for any picture is a circle.
fn corner_radius(query: &str) -> Option<u16> {
    match query.split('&').find_map(|part| part.strip_prefix("r=")) {
        None => Some(CIRCLE),
        Some(v) if !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()) => {
            Some(v.parse().unwrap_or(CIRCLE))
        }
        Some(_) => None,
    }
}

impl Request {
    /// Parses `kind/<number>[?v=<rev>]` (avatars also `&r=<radius>`); anything else is `None`.
    pub fn parse(id: &str) -> Option<Self> {
        let (path, query) = id.split_once('?').unwrap_or((id, ""));
        let (kind, n) = path.split_once('/')?;
        if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        match kind {
            "att" => n.parse().ok().map(|n| Self::Full(AttachmentId(n))),
            "thumb" => n.parse().ok().map(|n| Self::Thumb(AttachmentId(n))),
            "blurhash" => n.parse().ok().map(|n| Self::Blurhash(AttachmentId(n))),
            "strip" => n.parse().ok().map(|n| Self::Strip(AttachmentId(n))),
            "clip" => n.parse().ok().map(Self::Clip),
            "avatar" => Some(Self::Avatar {
                handle: n.parse().ok()?,
                radius: corner_radius(query)?,
            }),
            _ => None,
        }
    }
}

/// What a request yields, before it is framed for C++.
#[derive(PartialEq, Eq)]
pub enum Image {
    /// Nothing: the request fails (QML shows its own fallback).
    None,
    /// Encoded bytes of a known picture format; `corner` crops to a square with rounded corners.
    Encoded {
        /// The file's bytes (zeroized on drop; C++ zeroes its copy after decoding).
        bytes: Zeroizing<Vec<u8>>,
        /// What the bytes are ([`Codec::sniff`]): the one decoder Qt may use.
        codec: Codec,
        /// Crop to a square whose corners have this radius in pixels of the requested size
        /// (half the side or more: a circle); `None` keeps the picture as it is.
        corner: Option<u16>,
    },
    /// Raw pixels.
    Rgba {
        /// Width.
        width: u32,
        /// Height.
        height: u32,
        /// RGBA8888, `width * height * 4` bytes.
        pixels: Vec<u8>,
    },
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::Encoded {
                bytes,
                codec,
                corner,
            } => f
                .debug_struct("Encoded")
                .field("len", &bytes.len())
                .field("codec", codec)
                .field("corner", corner)
                .finish(),
            Self::Rgba { width, height, .. } => f
                .debug_struct("Rgba")
                .field("width", width)
                .field("height", height)
                .finish_non_exhaustive(),
        }
    }
}

/// Placeholder size for a requested size: the request's aspect ratio (else the picture's),
/// at most [`BLURHASH_MAX`] on the long side.
fn placeholder_size(req: (u32, u32), dims: Option<(u32, u32)>) -> (u32, u32) {
    let (w, h) = match req {
        (w, h) if w > 0 && h > 0 => (w, h),
        _ => dims.filter(|(w, h)| *w > 0 && *h > 0).unwrap_or((4, 3)),
    };
    let long = w.max(h);
    let scale = f64::from(BLURHASH_MAX) / f64::from(long);
    let fit = |v: u32| ((f64::from(v) * scale).round() as u32).clamp(1, BLURHASH_MAX);
    if long <= BLURHASH_MAX {
        (w.max(1), h.max(1))
    } else {
        (fit(w), fit(h))
    }
}

/// The stand-in for an attachment that cannot be shown: its blurhash, else a grey tile.
fn stand_in(store: &dyn MediaStore, entry: Option<&MediaEntry>, req: (u32, u32)) -> Image {
    // The small picture a video came with says more than its blurhash. The core kept only a
    // small JPEG, and the front-end reads it as JPEG and nothing else (`Codec::sniff`).
    if let Some(frame) = entry.and_then(|e| e.preview.as_deref())
        && Codec::sniff(frame) == Some(Codec::Jpeg)
    {
        return Image::Encoded {
            bytes: Zeroizing::new(frame.to_vec()),
            codec: Codec::Jpeg,
            corner: None,
        };
    }
    if let Some(e) = entry
        && let Some(hash) = e.blurhash.as_deref()
    {
        let (w, h) = placeholder_size(req, e.dims);
        if let Some(pixels) = store.blurhash(hash, w, h) {
            return Image::Rgba {
                width: w,
                height: h,
                pixels,
            };
        }
    }
    Image::Rgba {
        width: TILE,
        height: TILE,
        pixels: [128u8, 128, 128, 255].repeat((TILE * TILE) as usize),
    }
}

/// How big a picture is wanted: what picks the file or its thumbnail
/// ([`MediaEntry::timeline_blob`]) and the size of a stand-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    /// The physical size of the item that draws it (QML's `sourceSize`; a side of 0 is unset).
    Size(u32, u32),
    /// A longest edge: the entry's own size fitted to it (never enlarged), which is what a
    /// request for a thumbnail of `edge` px needs, since the 400 px thumbnail covers it exactly
    /// when the edge is at most 400 (`Size(edge, edge)` would ask to COVER a square and pick the
    /// file for any picture that is not square).
    Edge(u32),
}

/// The size `dims` has when fitted to a longest edge of `edge` (never enlarged); `(edge, edge)`
/// when the dimensions are not known.
pub fn fitted_size(dims: Option<(u32, u32)>, edge: u32) -> (u32, u32) {
    let Some((w, h)) = dims.filter(|(w, h)| *w > 0 && *h > 0) else {
        return (edge, edge);
    };
    let longest = w.max(h);
    if longest <= edge {
        return (w, h);
    }
    let side =
        |n: u32| (u64::from(n) * u64::from(edge) + u64::from(longest) / 2) / u64::from(longest);
    (
        u32::try_from(side(w)).unwrap_or(edge).max(1),
        u32::try_from(side(h)).unwrap_or(edge).max(1),
    )
}

/// Answers one provider request by id (blocking; worker threads only): Qt's `image://kourier/`
/// strings, parsed and handed to [`resolve_request`] with every codec Qt may decode.
pub fn resolve(store: &dyn MediaStore, id: &str, width: i32, height: i32) -> Image {
    let Some(req) = Request::parse(id) else {
        return Image::None;
    };
    // The size is the item's PHYSICAL size; an unset side arrives as 0 or less.
    let want = Want::Size(
        u32::try_from(width).unwrap_or(0),
        u32::try_from(height).unwrap_or(0),
    );
    resolve_request(store, req, want, &Codec::ALL)
}

/// The codec of the first bytes of `blob` when it is one of `decodable`.
fn decodable_head(store: &dyn MediaStore, blob: &MediaBlob, decodable: &[Codec]) -> Option<Codec> {
    let head = store.read_head(blob, SNIFF_BYTES as usize).ok()?;
    Codec::sniff(&head).filter(|c| decodable.contains(c))
}

/// Answers one request that is already parsed: the engine and Qt both come here. The file
/// whose bytes are served is the first of the entry's choice (the file or the thumbnail, by
/// `want` for [`Request::Thumb`]) and then its thumbnail whose format, sniffed from its first
/// 256 bytes, is one of `decodable` (an HEIC the front-end cannot decode gives the core's JPEG
/// thumbnail; a video, a document or a file of another format is never decrypted whole). Only
/// the file served is read whole. Nothing decodable gives the stand-in.
pub fn resolve_request(
    store: &dyn MediaStore,
    req: Request,
    want: Want,
    decodable: &[Codec],
) -> Image {
    resolve_request_capped(store, req, want, decodable, None)
}

/// The size of the plaintext of `blob` by its file's size; `None` when the file cannot be
/// looked at.
fn plain_size(blob: &MediaBlob) -> Option<u64> {
    let len = std::fs::metadata(&blob.path).ok()?.len();
    Some(len.saturating_sub(kourier_blob::sealed_len(0)))
}

/// The thumbnail blob the core made for `id` (never the file), when its first bytes are one of
/// `decodable`: what a failed preview of the file falls back to.
pub fn core_thumbnail(store: &dyn MediaStore, id: AttachmentId, decodable: &[Codec]) -> Image {
    let Ok(Some(entry)) = store.entry(id) else {
        return Image::None;
    };
    let Some(thumb) = &entry.thumb else {
        return Image::None;
    };
    let Some(codec) = decodable_head(store, thumb, decodable) else {
        return Image::None;
    };
    match store.read(thumb) {
        Ok(bytes) => Image::Encoded {
            bytes,
            codec,
            corner: None,
        },
        Err(_) => Image::None,
    }
}

/// The answer for a preview that cannot be made: one clear pixel, which a front-end does not
/// show. (A failed request would be a warning in the log for every video on a system without
/// ffmpeg.)
fn nothing() -> Image {
    Image::Rgba {
        width: 1,
        height: 1,
        pixels: vec![0; 4],
    }
}

/// The frame of a file waiting to be sent.
fn clip(store: &dyn MediaStore, number: u64) -> Image {
    let path = usize::try_from(number)
        .ok()
        .and_then(|n| clips().paths.get(n).cloned());
    match path.and_then(|path| store.local_video_still(&path)) {
        Some((width, height, pixels)) => Image::Rgba {
            width,
            height,
            pixels,
        },
        None => nothing(),
    }
}

/// The moving preview of a video that is here; nothing for anything else.
fn strip(store: &dyn MediaStore, id: AttachmentId) -> Image {
    let Ok(Some(entry)) = store.entry(id) else {
        return nothing();
    };
    let video = entry
        .is_video()
        .then(|| entry.blob(MediaVariant::Full))
        .flatten();
    match video.and_then(|blob| store.video_strip(blob)) {
        Some((width, height, pixels)) => Image::Rgba {
            width,
            height,
            pixels,
        },
        None => nothing(),
    }
}

/// [`resolve_request`] that never decrypts a file of more than `max_plain` bytes (by the size
/// of its encrypted file; `None` is no limit): such a file is skipped like one that is not a
/// picture, so the entry's thumbnail is served when it has one, else the stand-in. The engine
/// uses it so a contact's huge file is never read whole into memory.
pub fn resolve_request_capped(
    store: &dyn MediaStore,
    req: Request,
    want: Want,
    decodable: &[Codec],
    max_plain: Option<u64>,
) -> Image {
    let (id, thumb_request) = match req {
        Request::Avatar { handle, radius } => {
            // An avatar that is no picture of a known format fails like a missing one (initials).
            return match store.avatar(handle) {
                Ok(bytes) => match Codec::sniff(&bytes).filter(|c| decodable.contains(c)) {
                    Some(codec) => Image::Encoded {
                        bytes,
                        codec,
                        corner: Some(radius),
                    },
                    None => Image::None,
                },
                Err(_) => Image::None,
            };
        }
        Request::Full(id) | Request::Blurhash(id) => (id, false),
        Request::Thumb(id) => (id, true),
        Request::Strip(id) => return strip(store, id),
        Request::Clip(number) => return clip(store, number),
    };
    let size_of = |entry: Option<&MediaEntry>| match want {
        Want::Size(w, h) => (w, h),
        Want::Edge(edge) => fitted_size(entry.and_then(|e| e.dims), edge),
    };
    let entry = match store.entry(id) {
        Ok(Some(e)) => e,
        Ok(None) => return Image::None,
        Err(_) => return stand_in(store, None, size_of(None)),
    };
    let size = size_of(Some(&entry));
    let chosen = match req {
        Request::Full(_) => entry.blob(MediaVariant::Full),
        Request::Thumb(_) => entry.timeline_blob(size),
        _ => return stand_in(store, Some(&entry), size),
    };
    // The entry's choice first, then its thumbnail when that is another file.
    let mut candidates: Vec<&MediaBlob> = chosen.into_iter().collect();
    if let Some(thumb) = &entry.thumb
        && chosen != Some(thumb)
    {
        candidates.push(thumb);
    }
    let small_enough = |b: &MediaBlob| match max_plain {
        Some(max) => plain_size(b).is_none_or(|n| n <= max),
        None => true,
    };
    let mut pick = candidates.iter().enumerate().find_map(|(i, b)| {
        small_enough(b).then_some(())?;
        Some((i, decodable_head(store, b, decodable)?))
    });
    // The timeline does not decode a huge picture of a format that Qt decodes whole
    // (`MAX_TIMELINE_PIXELS`): the format is the file's bytes', not the sender's MIME type. A
    // thumbnail exists then (the file was chosen over it), so it is read.
    if thumb_request
        && let Some((0, codec)) = pick
        && chosen.is_some()
        && codec != Codec::Jpeg
        && entry.exceeds_timeline_pixels()
        && let Some(thumb) = candidates.get(1)
        && small_enough(thumb)
        && let Some(codec) = decodable_head(store, thumb, decodable)
    {
        pick = Some((1, codec));
    }
    let Some((i, codec)) = pick else {
        // Not a picture the front-end may decode, whatever its sender called it, or not
        // downloaded yet or unreadable: the placeholder.
        return stand_in(store, Some(&entry), size);
    };
    match store.read(candidates[i]) {
        Ok(bytes) => Image::Encoded {
            bytes,
            codec,
            corner: None,
        },
        Err(_) => stand_in(store, Some(&entry), size),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use kourier_model::{AccountId, AttachmentKind, AttachmentState, BlobKey};

    use super::*;

    /// A fake store: one image entry (id 1) whose file decrypts only with key `[1; 32]`, and
    /// one avatar (handle 5). The files hold `magic`, then a tag naming them.
    struct Fake {
        key: BlobKey,
        thumb: bool,
        magic: &'static [u8],
        /// What the thumbnail's bytes start with (`magic` when unset).
        thumb_magic: Option<&'static [u8]>,
        /// The picture's display size (`MediaEntry::dims`).
        dims: (u32, u32),
        /// What the sender called the file (its MIME type).
        label: &'static str,
        /// A real file standing for the entry's file (its size is what the cap looks at).
        file_path: Option<PathBuf>,
        reads: Mutex<Vec<&'static str>>,
    }

    const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    const SVG: &[u8] = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"8\" height=\"8\"/>";
    const EPS: &[u8] = b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 0 0 10 10\nshowpage\n";

    /// A file's bytes: `magic`, then `tag`.
    fn file(magic: &[u8], tag: &str) -> Vec<u8> {
        [magic, tag.as_bytes()].concat()
    }

    fn blob(key: BlobKey, mime: &str) -> MediaBlob {
        MediaBlob {
            path: PathBuf::from("/blobs/x"),
            key,
            mime: Some(mime.into()),
        }
    }

    impl MediaStore for Fake {
        fn entry(&self, attachment: AttachmentId) -> Result<Option<MediaEntry>, ReadError> {
            self.reads.lock().unwrap().push("entry");
            Ok((attachment == AttachmentId(1)).then(|| MediaEntry {
                attachment,
                account: AccountId(1),
                kind: AttachmentKind::Image,
                mime: Some(self.label.into()),
                state: AttachmentState::Local,
                file: Some(MediaBlob {
                    path: self
                        .file_path
                        .clone()
                        .unwrap_or_else(|| PathBuf::from("/blobs/x")),
                    ..blob(self.key.clone(), self.label)
                }),
                thumb: self.thumb.then(|| blob(self.key.clone(), "image/webp")),
                blurhash: Some("LKO2?U%2Tw=w]~RBVZRi};RPxuwH".into()),
                preview: None,
                dims: Some(self.dims),
            }))
        }

        fn read(&self, blob: &MediaBlob) -> Result<Zeroizing<Vec<u8>>, ReadError> {
            if blob.key.expose() != &[1; 32] {
                return Err(ReadError::Failed);
            }
            let tag = if blob.mime.as_deref() == Some("image/webp") {
                "thumb"
            } else {
                "full"
            };
            self.reads.lock().unwrap().push(tag);
            let magic = if tag == "thumb" {
                self.thumb_magic.unwrap_or(self.magic)
            } else {
                self.magic
            };
            Ok(Zeroizing::new(file(magic, tag)))
        }

        fn blurhash(&self, _hash: &str, width: u32, height: u32) -> Option<Vec<u8>> {
            Some(vec![7; (width * height * 4) as usize])
        }

        fn local_video_still(&self, path: &Path) -> Option<(u32, u32, Vec<u8>)> {
            self.reads.lock().unwrap().push("still");
            (path.extension().is_some_and(|e| e == "mp4")).then(|| (2, 1, vec![9; 8]))
        }

        fn avatar(&self, handle: u64) -> Result<Zeroizing<Vec<u8>>, ReadError> {
            match handle {
                5 => Ok(Zeroizing::new(file(self.magic, "avatar"))),
                6 => Err(ReadError::Failed),
                _ => Err(ReadError::Missing),
            }
        }
    }

    fn fake(key: [u8; 32], thumb: bool) -> Fake {
        Fake {
            key: BlobKey::new(key),
            thumb,
            magic: PNG,
            thumb_magic: None,
            dims: (640, 480),
            label: "image/jpeg",
            file_path: None,
            reads: Mutex::new(Vec::new()),
        }
    }

    /// The bytes after the PNG magic, and `corner`, of a PNG handed to Qt.
    fn encoded(img: &Image) -> Option<(&[u8], Option<u16>)> {
        match img {
            Image::Encoded {
                bytes,
                codec: Codec::Png,
                corner,
            } => Some((bytes.strip_prefix(PNG)?, *corner)),
            _ => None,
        }
    }

    #[test]
    fn ids_parse_strictly() {
        assert_eq!(
            Request::parse("thumb/12?v=3"),
            Some(Request::Thumb(AttachmentId(12)))
        );
        assert_eq!(
            Request::parse("att/7"),
            Some(Request::Full(AttachmentId(7)))
        );
        assert_eq!(
            Request::parse("avatar/5?v=0"),
            Some(Request::Avatar {
                handle: 5,
                radius: CIRCLE
            })
        );
        assert_eq!(
            Request::parse("blurhash/1?v=9"),
            Some(Request::Blurhash(AttachmentId(1)))
        );
        for bad in [
            "",
            "thumb",
            "thumb/",
            "thumb/-1",
            "thumb/1x",
            "file/1",
            "avatar/../1",
            "avatar/5?r=",
            "avatar/5?v=0&r=-3",
            "avatar/5?r=8px",
        ] {
            assert_eq!(Request::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_timeline_gets_the_file_where_its_thumbnail_would_be_stretched() {
        let tag = |store: &Fake, id: &str, w, h| match encoded(&resolve(store, id, w, h)) {
            Some((bytes, None)) => String::from_utf8_lossy(bytes).into_owned(),
            other => panic!("{id} {w}x{h}: {other:?}"),
        };
        // A phone photo, 3000 × 4000: the thumbnail is 300 × 400.
        let mut store = fake([1; 32], true);
        store.dims = (3000, 4000);
        // Scale 2: the bubble is 576 × 768 pixels, the thumbnail would be stretched 1.9 times.
        assert_eq!(tag(&store, "thumb/1?v=1", 576, 768), "full");
        // Scale 1.25 (the user's display): 360 × 480 against 300 × 400.
        assert_eq!(tag(&store, "thumb/1?v=1", 360, 480), "full");
        // What the thumbnail covers is still drawn from it: a 100 × 75 request (a quote's
        // picture, an album's small tile), and 200 × 267 (the thumbnail halved).
        assert_eq!(tag(&store, "thumb/1?v=1", 100, 75), "thumb");
        assert_eq!(tag(&store, "thumb/1?v=1", 200, 267), "thumb");
        // No size asked (QML's unset `sourceSize` is 0 or -1): the thumbnail, as before.
        assert_eq!(tag(&store, "thumb/1?v=1", 0, 0), "thumb");
        assert_eq!(tag(&store, "thumb/1?v=1", -1, -1), "thumb");
        // The viewer's request is the file whatever the size.
        assert_eq!(tag(&store, "att/1?v=1", 100, 75), "full");
        // A landscape 4000 × 3000 at scale 1 (288 × 216) is covered by 400 × 300.
        store.dims = (4000, 3000);
        assert_eq!(tag(&store, "thumb/1?v=1", 288, 216), "thumb");
        assert_eq!(tag(&store, "thumb/1?v=1", 576, 432), "full");
        // Without a thumbnail every size gets the file.
        let mut no_thumb = fake([1; 32], false);
        no_thumb.dims = (3000, 4000);
        assert_eq!(tag(&no_thumb, "thumb/1", 100, 75), "full");
    }

    #[test]
    fn a_huge_picture_is_drawn_from_its_thumbnail_unless_its_bytes_are_a_jpeg() {
        // What the provider is handed for `thumb/1` asked at 576 × 432: the codec and the tag
        // of the file it came from.
        let served = |store: &Fake| match resolve(store, "thumb/1?v=1", 576, 432) {
            Image::Encoded { bytes, codec, .. } => {
                let tag = bytes.strip_prefix(store.magic).unwrap_or(&bytes[..]);
                (codec, String::from_utf8_lossy(tag).into_owned())
            }
            _ => panic!("not an encoded picture"),
        };
        let huge = (5000, 4000);
        // A PNG that the sender called a JPEG: the thumbnail (its MIME type decides nothing).
        let mut png = fake([1; 32], true);
        png.dims = huge;
        png.label = "image/jpeg";
        assert_eq!(served(&png), (Codec::Png, "thumb".into()));
        png.label = "image/png";
        assert_eq!(served(&png), (Codec::Png, "thumb".into()));
        // The same size and a JPEG's bytes: the file, even when called a PNG.
        let mut jpeg = fake([1; 32], true);
        jpeg.magic = &[0xff, 0xd8, 0xff, 0xe0, 0, 16];
        jpeg.dims = huge;
        jpeg.label = "image/png";
        assert_eq!(served(&jpeg), (Codec::Jpeg, "full".into()));
        // At the limit a PNG is still drawn from its file; a row above it is not.
        png.dims = (4096, 4096);
        assert_eq!(served(&png), (Codec::Png, "full".into()));
        png.dims = (4096, 4097);
        assert_eq!(served(&png), (Codec::Png, "thumb".into()));
        // Without a thumbnail there is nothing to fall back to: the file.
        let mut alone = fake([1; 32], false);
        alone.dims = huge;
        assert_eq!(served(&alone), (Codec::Png, "full".into()));
        // The viewer's request is the file, whatever its size.
        png.dims = huge;
        assert!(matches!(
            resolve(&png, "att/1?v=1", 0, 0),
            Image::Encoded { codec: Codec::Png, ref bytes, .. } if bytes.ends_with(b"full")
        ));
    }

    #[test]
    fn an_avatar_request_carries_its_corner_radius() {
        let avatar = |id| match Request::parse(id) {
            Some(Request::Avatar { handle, radius }) => Some((handle, radius)),
            _ => None,
        };
        assert_eq!(avatar("avatar/5?v=0&r=8"), Some((5, 8)));
        assert_eq!(avatar("avatar/5?r=8&v=0"), Some((5, 8)));
        // A square avatar, as an old theme with sharp corners has it.
        assert_eq!(avatar("avatar/5?v=1&r=0"), Some((5, 0)));
        // No radius, or one no picture reaches: a circle.
        assert_eq!(avatar("avatar/5"), Some((5, CIRCLE)));
        assert_eq!(avatar("avatar/5?v=2"), Some((5, CIRCLE)));
        assert_eq!(avatar("avatar/5?r=99999999999"), Some((5, CIRCLE)));
        // Only an avatar has corners.
        assert_eq!(
            Request::parse("thumb/5?r=8"),
            Some(Request::Thumb(AttachmentId(5)))
        );
    }

    #[test]
    fn thumbnails_fall_back_to_the_file_and_avatars_are_cut_to_their_corners() {
        let store = fake([1; 32], true);
        assert_eq!(
            encoded(&resolve(&store, "thumb/1?v=1", 200, 150)),
            Some((&b"thumb"[..], None))
        );
        assert_eq!(
            encoded(&resolve(&store, "att/1?v=1", 0, 0)),
            Some((&b"full"[..], None))
        );
        let no_thumb = fake([1; 32], false);
        assert_eq!(
            encoded(&resolve(&no_thumb, "thumb/1", 64, 48)),
            Some((&b"full"[..], None))
        );
        assert_eq!(
            encoded(&resolve(&store, "avatar/5?v=0", 40, 40)),
            Some((&b"avatar"[..], Some(CIRCLE)))
        );
        assert_eq!(
            encoded(&resolve(&store, "avatar/5?v=0&r=6", 40, 40)),
            Some((&b"avatar"[..], Some(6)))
        );
        assert_eq!(
            encoded(&resolve(&store, "avatar/5?v=0&r=0", 40, 40)),
            Some((&b"avatar"[..], Some(0)))
        );
        assert!(matches!(
            resolve(&store, "avatar/5?r=300", 40, 40),
            Image::Encoded {
                corner: Some(300),
                ..
            }
        ));
        // Avatars that fail leave the initials to QML.
        assert_eq!(resolve(&store, "avatar/6", 40, 40), Image::None);
        assert_eq!(resolve(&store, "avatar/99", 40, 40), Image::None);
        assert_eq!(resolve(&store, "nonsense", 40, 40), Image::None);
        assert_eq!(resolve(&store, "thumb/2", 40, 40), Image::None, "unknown");
    }

    #[test]
    fn a_wrong_key_shows_the_placeholder_instead_of_failing() {
        let store = fake([2; 32], true);
        match resolve(&store, "thumb/1?v=1", 64, 48) {
            Image::Rgba {
                width,
                height,
                pixels,
            } => {
                assert_eq!((width, height), (32, 24), "blurhash at the request's ratio");
                assert_eq!(pixels.len(), 32 * 24 * 4);
            }
            other => panic!("expected a placeholder, got {other:?}"),
        }
        match resolve(&store, "blurhash/1", 0, 0) {
            Image::Rgba { width, height, .. } => assert_eq!((width, height), (32, 24)),
            other => panic!("{other:?}"),
        }
        match resolve(&store, "blurhash/1", 8, 8) {
            Image::Rgba {
                width,
                height,
                pixels,
            } => {
                assert_eq!((width, height), (8, 8));
                assert_eq!(pixels.len(), 8 * 8 * 4);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_decoder_is_chosen_from_the_content_and_only_for_known_pictures() {
        let ftyp = |brands: &[&[u8; 4]]| {
            let mut b = Vec::new();
            b.extend_from_slice(&(8 + 8 + 4 * (brands.len() as u32 - 1)).to_be_bytes());
            b.extend_from_slice(b"ftyp");
            b.extend_from_slice(brands[0]);
            b.extend_from_slice(&[0; 4]);
            for brand in &brands[1..] {
                b.extend_from_slice(*brand);
            }
            b.extend_from_slice(&[0; 32]);
            b
        };
        let mut bmp = b"BM".to_vec();
        bmp.extend_from_slice(&[70, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0]);
        let known: [(Vec<u8>, Codec); 11] = [
            (vec![0xff, 0xd8, 0xff, 0xe0, 0, 16], Codec::Jpeg),
            (file(PNG, "…"), Codec::Png),
            (b"GIF89a\x01\x00".to_vec(), Codec::Gif),
            (b"GIF87a\x01\x00".to_vec(), Codec::Gif),
            (b"RIFF\x10\x00\x00\x00WEBPVP8 ".to_vec(), Codec::Webp),
            (bmp, Codec::Bmp),
            (vec![0xff, 0x0a, 0x00], Codec::Jxl),
            (b"\0\0\0\x0cJXL \r\n\x87\n".to_vec(), Codec::Jxl),
            (ftyp(&[b"avif", b"mif1", b"miaf"]), Codec::Avif),
            // The AVIF brand may be a compatible brand only.
            (ftyp(&[b"mif1", b"avif"]), Codec::Avif),
            (ftyp(&[b"heic", b"mif1"]), Codec::Heif),
        ];
        for (bytes, codec) in &known {
            assert_eq!(Codec::sniff(bytes), Some(*codec), "{codec:?}");
        }
        // What Qt would also decode by content if it were asked: documents, vector graphics,
        // PostScript (through Ghostscript), camera raw, layered formats, videos.
        let refused: [&[u8]; 14] = [
            SVG,
            b"<?xml version=\"1.0\"?><svg/>",
            EPS,
            b"%PDF-1.7\n",
            b"8BPS\x00\x01",
            b"II*\x00\x08\x00\x00\x00",
            b"MM\x00*\x00\x00\x00\x08",
            b"gimp xcf file\0",
            b"\x00\x00\x01\x00\x01\x00\x10\x10",
            b"BM, a text that starts like a bitmap",
            b"RIFF\x10\x00\x00\x00WAVEfmt ",
            &ftyp(&[b"isom", b"mp42"]),
            b"GIF",
            b"",
        ];
        for bytes in refused {
            assert_eq!(
                Codec::sniff(bytes),
                None,
                "{:?}",
                &bytes[..bytes.len().min(8)]
            );
        }
        assert_eq!(Codec::ALL.len(), 8);
        for codec in Codec::ALL {
            assert_eq!(codec.animates(), matches!(codec, Codec::Gif | Codec::Webp));
            assert!(!codec.name().is_empty());
        }
    }

    #[test]
    fn a_file_that_claims_to_be_a_picture_shows_the_thumbnail_it_comes_with() {
        // Decided (X4a review 2): a file whose bytes are no picture of a known format (a ZIP,
        // a PDF) but that has a thumbnail blob shows THAT, in the timeline and the viewer,
        // where main showed the stand-in. The thumbnail is a picture the core made itself.
        for content in [b"%PDF-1.7\n".as_slice(), b"PK\x03\x04zip".as_slice()] {
            let mut store = fake([1; 32], true);
            store.magic = content;
            store.thumb_magic = Some(PNG);
            for id in ["thumb/1?v=1", "att/1?v=1"] {
                let img = resolve(&store, id, 64, 48);
                assert_eq!(encoded(&img).map(|(b, _)| b), Some(&b"thumb"[..]), "{id}");
            }
        }
    }

    #[test]
    fn what_is_no_known_picture_is_never_handed_to_qt() {
        for content in [SVG, EPS, b"%PDF-1.7\n".as_slice()] {
            let mut store = fake([1; 32], true);
            store.magic = content;
            // An attachment shows its placeholder, whichever variant is asked for.
            for id in ["thumb/1?v=1", "att/1?v=1"] {
                match resolve(&store, id, 64, 48) {
                    Image::Rgba { width, height, .. } => assert_eq!((width, height), (32, 24)),
                    other => panic!("{id}: expected the placeholder, got {other:?}"),
                }
            }
            // An avatar fails, so the initials stay.
            assert_eq!(resolve(&store, "avatar/5", 40, 40), Image::None);
            // The file was read (it is the content that is refused, not the request).
            assert!(store.reads.lock().unwrap().contains(&"full"));
        }
    }

    #[test]
    fn a_placeholder_keeps_the_requests_ratio_within_the_cap() {
        assert_eq!(placeholder_size((0, 0), None), (4, 3));
        assert_eq!(placeholder_size((1200, 300), None), (32, 8));
    }

    const HEIC: &[u8] = &[
        0, 0, 0, 0x18, b'f', b't', b'y', b'p', b'h', b'e', b'i', b'c', 0, 0, 0, 0, b'm', b'i',
        b'f', b'1', 0, 0, 0, 0,
    ];

    #[test]
    fn a_file_over_the_cap_is_never_decrypted_and_the_thumbnail_is_served() {
        let dir = std::env::temp_dir().join(format!("kourier-cap-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("big");
        // A sparse file of 3 MiB stands for the entry's file.
        std::fs::File::create(&big)
            .unwrap()
            .set_len(3 * 1024 * 1024)
            .unwrap();
        let mut f = fake([1; 32], true);
        f.file_path = Some(big);
        let full = Request::Full(AttachmentId(1));
        // Under the cap (or without one) the file is read.
        let img = resolve_request_capped(&f, full, Want::Edge(1024), &Codec::ALL, Some(4 << 20));
        assert_eq!(encoded(&img).map(|(b, _)| b), Some(&b"full"[..]));
        let img = resolve_request(&f, full, Want::Edge(1024), &Codec::ALL);
        assert_eq!(encoded(&img).map(|(b, _)| b), Some(&b"full"[..]));
        // Over it the file is skipped, not read, and the thumbnail comes back.
        f.reads.lock().unwrap().clear();
        let img = resolve_request_capped(&f, full, Want::Edge(1024), &Codec::ALL, Some(1 << 20));
        assert_eq!(encoded(&img).map(|(b, _)| b), Some(&b"thumb"[..]));
        assert!(
            !f.reads.lock().unwrap().contains(&"full"),
            "{:?}",
            f.reads.lock().unwrap()
        );
        // Nothing small enough and no thumbnail: the stand-in.
        let mut g = fake([1; 32], false);
        g.file_path = f.file_path.clone();
        let img = resolve_request_capped(&g, full, Want::Edge(1024), &Codec::ALL, Some(1 << 20));
        assert!(matches!(img, Image::Rgba { .. }), "{img:?}");
        // The core's thumbnail by itself, whatever the entry chooses.
        let img = core_thumbnail(&f, AttachmentId(1), &Codec::ALL);
        assert_eq!(encoded(&img).map(|(b, _)| b), Some(&b"thumb"[..]));
        assert!(matches!(
            core_thumbnail(&g, AttachmentId(1), &Codec::ALL),
            Image::None
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_undecodable_file_gives_the_cores_thumbnail() {
        let mut f = fake([1; 32], true);
        f.magic = HEIC;
        f.thumb_magic = Some(PNG);
        f.dims = (4032, 3024);
        let png_only = [Codec::Png, Codec::Jpeg];
        // Asked at the full size, the entry chooses the file: HEIC, which cannot be decoded.
        let img = resolve_request(
            &f,
            Request::Full(AttachmentId(1)),
            Want::Edge(1024),
            &png_only,
        );
        assert_eq!(encoded(&img).map(|(b, _)| b), Some(&b"thumb"[..]));
        // A front-end that decodes HEIC gets the file.
        let img = resolve_request(
            &f,
            Request::Full(AttachmentId(1)),
            Want::Edge(1024),
            &Codec::ALL,
        );
        assert!(matches!(
            img,
            Image::Encoded {
                codec: Codec::Heif,
                ..
            }
        ));
        // Nothing decodable at all (no thumbnail): the stand-in.
        let mut g = fake([1; 32], false);
        g.magic = HEIC;
        let img = resolve_request(
            &g,
            Request::Full(AttachmentId(1)),
            Want::Edge(1024),
            &png_only,
        );
        assert!(matches!(img, Image::Rgba { .. }));
    }

    #[test]
    fn an_edge_asks_for_the_fitted_size_not_a_square() {
        assert_eq!(fitted_size(Some((4000, 3000)), 400), (400, 300));
        assert_eq!(fitted_size(Some((300, 200)), 400), (300, 200));
        assert_eq!(fitted_size(None, 400), (400, 400));
        let mut f = fake([1; 32], true);
        f.dims = (4000, 3000);
        f.thumb_magic = Some(PNG);
        f.magic = PNG;
        // At edge 400 the 400 x 300 thumbnail is exactly the fit: the file is not read.
        let img = resolve_request(
            &f,
            Request::Thumb(AttachmentId(1)),
            Want::Edge(400),
            &Codec::ALL,
        );
        assert_eq!(encoded(&img).map(|(b, _)| b), Some(&b"thumb"[..]));
        let img = resolve_request(
            &f,
            Request::Thumb(AttachmentId(1)),
            Want::Edge(1024),
            &Codec::ALL,
        );
        assert_eq!(encoded(&img).map(|(b, _)| b), Some(&b"full"[..]));
    }

    /// A store that fails when a whole file is read: only heads may be.
    struct HeadOnly(Fake);
    impl MediaStore for HeadOnly {
        fn entry(&self, a: AttachmentId) -> Result<Option<MediaEntry>, ReadError> {
            self.0.entry(a)
        }
        fn read(&self, _: &MediaBlob) -> Result<Zeroizing<Vec<u8>>, ReadError> {
            panic!("a whole file was decrypted");
        }
        fn read_head(&self, blob: &MediaBlob, max: usize) -> Result<Zeroizing<Vec<u8>>, ReadError> {
            let mut b = self.0.read(blob)?;
            b.truncate(max);
            Ok(b)
        }
        fn blurhash(&self, h: &str, w: u32, ht: u32) -> Option<Vec<u8>> {
            self.0.blurhash(h, w, ht)
        }
        fn avatar(&self, h: u64) -> Result<Zeroizing<Vec<u8>>, ReadError> {
            self.0.avatar(h)
        }
    }

    #[test]
    fn a_file_of_no_known_format_is_never_decrypted_whole() {
        let mut f = fake([1; 32], false);
        f.magic = b"\x00\x00\x00\x20ftypmp42 a video";
        let img = resolve_request(
            &HeadOnly(f),
            Request::Full(AttachmentId(1)),
            Want::Edge(400),
            &Codec::ALL,
        );
        assert!(matches!(img, Image::Rgba { .. }));
    }

    #[test]
    fn a_frame_of_a_file_to_send_is_asked_by_number_and_never_by_path() {
        let store = fake([1; 32], false);
        let video = clip_request(Path::new("/somewhere/a clip.mp4"));
        let other = clip_request(Path::new("/somewhere/broken.mov"));
        assert!(video.starts_with("clip/") && video != other);
        assert_eq!(clip_request(Path::new("/somewhere/a clip.mp4")), video);
        let frame = Image::Rgba {
            width: 2,
            height: 1,
            pixels: vec![9; 8],
        };
        assert_eq!(resolve(&store, &format!("{video}?v=7"), 36, 36), frame);
        // No frame can be made: one clear pixel, not a failed request.
        assert_eq!(resolve(&store, &other, 36, 36), nothing());
        store.reads.lock().unwrap().clear();
        // A number nobody was given, or a path where the number goes, reads no file.
        assert_eq!(resolve(&store, "clip/999999", 36, 36), nothing());
        assert_eq!(resolve(&store, "clip//etc/passwd", 36, 36), Image::None);
        assert!(store.reads.lock().unwrap().is_empty());
    }
}
