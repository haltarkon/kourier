//! What the engine serves of attachments (X4a): `media.thumb`'s pictures, and the pool that
//! makes them.
//!
//! A client addresses an attachment by its id (the `image://kourier/…` strings are Qt's, §8.6):
//! [`thumb`] asks the moved picture reader ([`kourier_app::picture::resolve_request`]) for the
//! bytes the timeline would draw from, then [`kourier_media::preview`] decodes them under the
//! bomb limits, cuts them to the edge and encodes them again without metadata. Decoding and
//! decrypting block: they run on [`DecodePool`]'s two threads, never on the hub's.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use kourier_app::picture::{
    BLURHASH_MAX, Codec, Image, MediaStore, Request, Want, core_thumbnail, resolve_request,
    resolve_request_capped,
};
use kourier_model::{AttachmentId, AttachmentKind};
use kourier_wire::dto::{ThumbParams, ThumbResult, ThumbVariant};
use kourier_wire::rpc::{self, RpcError};
use kourier_wire::{PROTOCOL, error};

use crate::hub::{Answer, HubMsg};

/// The formats a client's webview decodes (and the only ones a picture is made from):
/// everything else (HEIF, AVIF, JXL, a video) is shown from the core's own thumbnail when it
/// has one.
pub const DECODABLE: [Codec; 5] = [Codec::Jpeg, Codec::Png, Codec::Gif, Codec::Webp, Codec::Bmp];

/// The most plaintext bytes of a file that is read whole for a preview. A larger file is not
/// decrypted: the core's thumbnail is served instead (a picture of this size is far past what a
/// chat carries, and every scroll would read it again).
pub const MAX_SOURCE_BYTES: u64 = 64 * 1024 * 1024;

/// Decode threads.
pub const WORKERS: usize = 2;
/// Jobs that may wait for a worker; the next one is answered [`error::BUSY`].
pub const QUEUE: usize = 256;
/// How long a request may wait for its answer (as `avatar.get`).
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);

fn not_found(why: &str) -> RpcError {
    RpcError::new(error::NOT_FOUND, why)
}

/// The preview of the file the entry chooses, else of its thumbnail blob.
fn preview_of(
    store: &dyn MediaStore,
    req: Request,
    edge: u32,
) -> Result<kourier_media::Preview, RpcError> {
    let image = resolve_request_capped(
        store,
        req,
        Want::Edge(edge),
        &DECODABLE,
        Some(MAX_SOURCE_BYTES),
    );
    let Image::Encoded { bytes, .. } = image else {
        // Nothing decodable (a stand-in, a video, not downloaded, gone): no picture.
        return Err(not_found("no picture"));
    };
    match kourier_media::preview(&bytes, edge) {
        Ok(p) => Ok(p),
        Err(_) => {
            // Too large to decode, or damaged: the thumbnail the core made, when it has one
            // (read as that blob, not resolved again: a resolve could choose the file again).
            let id = match req {
                Request::Full(id) | Request::Thumb(id) | Request::Blurhash(id) => id,
                Request::Avatar { .. } | Request::Strip(_) | Request::Clip(_) => {
                    return Err(not_found("no picture"));
                }
            };
            let Image::Encoded { bytes, .. } = core_thumbnail(store, id, &DECODABLE) else {
                return Err(not_found("no picture"));
            };
            kourier_media::preview(&bytes, edge).map_err(|_| not_found("no picture"))
        }
    }
}

/// The animation of the entry's file, as the preview keeps it, when the file is one that is
/// kept (an animated GIF or WebP of at most [`kourier_media::MAX_KEPT_ANIMATION`] bytes): a
/// larger file is not even decrypted, and nothing is decoded.
fn animation_of(
    store: &dyn MediaStore,
    id: AttachmentId,
    edge: u32,
) -> Option<kourier_media::Encoded> {
    // The file's own bytes: the capped resolve skips a file over the animation limit (its
    // plaintext size is estimated from the stored file and errs high, so a file just under the
    // limit may be skipped), so the thumbnail comes back instead and is no animation.
    let Image::Encoded { bytes, .. } = resolve_request_capped(
        store,
        Request::Full(id),
        Want::Edge(edge),
        &DECODABLE,
        Some(kourier_media::MAX_KEPT_ANIMATION as u64),
    ) else {
        return None;
    };
    kourier_media::kept_animation(&bytes).ok().flatten()
}

/// The blurhash stand-in as a small PNG; `None` for an attachment without a blurhash.
fn blurhash_png(
    store: &dyn MediaStore,
    id: AttachmentId,
) -> Result<kourier_media::Encoded, RpcError> {
    let entry = match store.entry(id) {
        Ok(Some(e)) => e,
        _ => return Err(not_found("no such attachment")),
    };
    if entry.blurhash.is_none() {
        return Err(not_found("no blurhash"));
    }
    match resolve_request(
        store,
        Request::Blurhash(id),
        Want::Edge(BLURHASH_MAX),
        &DECODABLE,
    ) {
        Image::Rgba {
            width,
            height,
            pixels,
        } => kourier_media::rgba_png(width, height, pixels)
            .map_err(|_| not_found("no blurhash picture")),
        _ => Err(not_found("no blurhash picture")),
    }
}

/// Answers `media.thumb` (blocking: decrypts and decodes; pool threads only).
pub fn thumb(store: &dyn MediaStore, p: &ThumbParams) -> Result<ThumbResult, RpcError> {
    let id = AttachmentId(p.attachment);
    let edge = p.edge.clamp(1, kourier_media::MAX_PREVIEW_EDGE);
    let encoded = match p.variant {
        ThumbVariant::Blurhash => blurhash_png(store, id)?,
        ThumbVariant::Thumb => {
            // The core's thumbnail of a GIF or WebP is its first frame as a still: an animation
            // that plays is read from the file (the sender's type only picks WHICH file to read;
            // what is served is decided by the bytes).
            let may_animate = matches!(store.entry(id), Ok(Some(e))
            if e.file.is_some()
                && (e.kind == AttachmentKind::Gif
                    || e.mime.as_deref().is_some_and(|m| {
                        m.eq_ignore_ascii_case("image/gif") || m.eq_ignore_ascii_case("image/webp")
                    })));
            match may_animate.then(|| animation_of(store, id, edge)).flatten() {
                Some(kept) => kept,
                None => preview_of(store, Request::Thumb(id), edge)?.image,
            }
        }
        ThumbVariant::Full => preview_of(store, Request::Full(id), edge)?.image,
    };
    // The frame holds 16 MiB of JSON: the preview keeps within `MAX_PREVIEW_BYTES`, a kept
    // animation within 4 MiB; this is the last guard.
    if encoded.bytes.len() > kourier_media::MAX_PREVIEW_BYTES {
        return Err(not_found("picture too large"));
    }
    Ok(ThumbResult {
        mime: encoded.mime.to_owned(),
        data: base64::engine::general_purpose::STANDARD.encode(&encoded.bytes),
        width: encoded.width,
        height: encoded.height,
    })
}

/// The edge of a strip chip's picture.
const STRIP_EDGE: u32 = 256;

/// Answers `strip.thumb` (blocking; pool threads only): the picture file at `path`, a CANONICAL
/// path the caller has checked, opened from `/` without following a link at any component
/// (a regular file, at most [`MAX_SOURCE_BYTES`]) and cut to a small picture without metadata.
pub fn strip_thumb(path: &std::path::Path) -> Result<ThumbResult, RpcError> {
    use std::io::Read as _;
    let file = kourier_app::folders::open_regular_below_root(path)
        .ok_or_else(|| not_found("no picture"))?;
    let meta = file.metadata().map_err(|_| not_found("no picture"))?;
    if !meta.is_file() || meta.len() > MAX_SOURCE_BYTES {
        return Err(not_found("no picture"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_SOURCE_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|_| not_found("no picture"))?;
    // Only what the reader would decode by its first bytes (never by the name).
    if !Codec::sniff(&bytes).is_some_and(|c| DECODABLE.contains(&c)) {
        return Err(not_found("no picture"));
    }
    let p = kourier_media::preview(&bytes, STRIP_EDGE).map_err(|_| not_found("no picture"))?;
    let encoded = p.image;
    if encoded.bytes.len() > kourier_media::MAX_PREVIEW_BYTES {
        return Err(not_found("picture too large"));
    }
    Ok(ThumbResult {
        mime: encoded.mime.to_owned(),
        data: base64::engine::general_purpose::STANDARD.encode(&encoded.bytes),
        width: encoded.width,
        height: encoded.height,
    })
}

/// How much of a copy's start its type is read from (an ISO-BMFF file's brands and a Matroska
/// `DocType` need more than 64 bytes).
const SNIFF_HEAD: u64 = 256;

/// Looks at the plaintext copy `media.open` is about to hand out (blocking: pool threads only):
/// it must be a regular file inside `media_dir` (the profile's tmpfs media directory) by its
/// real path as well as by its name, and its type is read from its first bytes, never from
/// what the sender said. The path is given back as it came (the client compares it with
/// `hello`'s `mediaDir`). Fails with [`error::UNAVAILABLE`] for a place outside the directory.
pub fn look_at_copy(
    media_dir: &std::path::Path,
    path: &std::path::Path,
) -> Result<kourier_wire::dto::OpenResult, RpcError> {
    use std::io::Read as _;
    use std::path::Component;
    let outside = || {
        RpcError::new(
            error::UNAVAILABLE,
            "the copy is outside the media directory",
        )
    };
    if !path.is_absolute()
        || !path.starts_with(media_dir)
        || path.components().any(|c| matches!(c, Component::ParentDir))
    {
        return Err(outside());
    }
    let (Ok(root), Ok(real)) = (media_dir.canonicalize(), path.canonicalize()) else {
        return Err(not_found("the copy is not there"));
    };
    if !real.starts_with(&root) {
        return Err(outside());
    }
    let shown = path
        .to_str()
        .ok_or_else(|| RpcError::new(error::UNAVAILABLE, "the copy has no usable name"))?;
    let file = std::fs::File::open(&real).map_err(|_| not_found("the copy is not there"))?;
    let meta = file
        .metadata()
        .map_err(|_| not_found("the copy is not there"))?;
    if !meta.is_file() {
        return Err(not_found("the copy is not a file"));
    }
    let mut head = Vec::new();
    file.take(SNIFF_HEAD)
        .read_to_end(&mut head)
        .map_err(|_| not_found("the copy is not readable"))?;
    Ok(kourier_wire::dto::OpenResult {
        path: shown.to_owned(),
        mime: kourier_media::sniff_mime(&head)
            .unwrap_or("application/octet-stream")
            .to_owned(),
        size: meta.len(),
    })
}

/// One piece of work for the pool.
pub struct Job {
    /// The hub's ticket for the answer.
    pub ticket: u64,
    /// The work; its panic is caught and answered as an internal error.
    pub run: Box<dyn FnOnce() -> Answer + Send>,
    /// Set by the hub when the client left: the job is skipped.
    pub gone: Arc<AtomicBool>,
    /// After this the hub has answered "no picture in time": the job is skipped.
    pub deadline: Instant,
}

/// Two threads and a bounded queue: a chat with 50 pictures never makes 50 threads, and a
/// flood beyond the queue is answered [`error::BUSY`] at once.
pub struct DecodePool {
    tx: SyncSender<Job>,
}

impl DecodePool {
    /// `workers` threads named `engine-decode-<n>`, a queue of `queue` jobs; their answers go
    /// to the hub through `feed` as [`HubMsg::Answered`].
    pub fn new(workers: usize, queue: usize, feed: std::sync::mpsc::Sender<HubMsg>) -> Self {
        let (tx, rx) = sync_channel::<Job>(queue);
        let rx = Arc::new(Mutex::new(rx));
        for n in 0..workers {
            let rx = Arc::clone(&rx);
            let feed = feed.clone();
            let spawned = std::thread::Builder::new()
                .name(format!("engine-decode-{n}"))
                .spawn(move || worker(&rx, &feed));
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "a decode thread did not start");
            }
        }
        Self { tx }
    }

    /// Queues `job`; `Err` with the code to answer: [`error::BUSY`] for a full queue.
    pub fn submit(&self, job: Job) -> Result<(), RpcError> {
        self.tx.try_send(job).map_err(|e| match e {
            TrySendError::Full(_) => RpcError::new(error::BUSY, "the engine is busy, ask again"),
            TrySendError::Disconnected(_) => {
                RpcError::new(error::UNAVAILABLE, "the decode pool has stopped")
            }
        })
    }
}

fn worker(rx: &Mutex<Receiver<Job>>, feed: &std::sync::mpsc::Sender<HubMsg>) {
    loop {
        // One worker waits in `recv`, the others wait for the lock: a job goes to whoever is
        // free. The lock is held only while waiting, never while working.
        let job = {
            let Ok(rx) = rx.lock() else { return };
            match rx.recv_timeout(Duration::from_secs(3600)) {
                Ok(job) => job,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        };
        if job.gone.load(Ordering::Relaxed) || Instant::now() >= job.deadline {
            continue;
        }
        let answer = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job.run))
            .unwrap_or_else(|_| Err(RpcError::new(rpc::code::INTERNAL_ERROR, "decode failed")));
        if feed
            .send(HubMsg::Answered {
                ticket: job.ticket,
                answer,
            })
            .is_err()
        {
            return;
        }
    }
}

/// The version of the wire this module's answers belong to (a client of another one never
/// gets here: `hello` refuses it).
pub const _WIRE: u32 = PROTOCOL;

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    fn job(ticket: u64, run: impl FnOnce() -> Answer + Send + 'static) -> Job {
        Job {
            ticket,
            run: Box::new(run),
            gone: Arc::new(AtomicBool::new(false)),
            deadline: Instant::now() + Duration::from_secs(30),
        }
    }

    fn answered(rx: &Receiver<HubMsg>) -> (u64, Answer) {
        match rx.recv_timeout(Duration::from_secs(10)).expect("an answer") {
            HubMsg::Answered { ticket, answer } => (ticket, answer),
            _ => panic!("not an answer"),
        }
    }

    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

    fn png() -> Vec<u8> {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD
            .decode(PNG)
            .expect("png")
    }

    #[test]
    fn a_picture_below_a_directory_that_can_only_be_searched_gets_a_thumbnail() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().expect("tempdir");
        let d = t.path().canonicalize().expect("canon");
        let dir = d.join("0311");
        std::fs::create_dir(&dir).expect("mkdir");
        std::fs::write(dir.join("pic.png"), png()).expect("write");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o311)).expect("chmod");
        let got = strip_thumb(&dir.join("pic.png"));
        // (Restored before the assertions and before the temp dir goes.)
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        got.expect("a thumbnail");
    }

    #[test]
    fn a_thumb_is_not_made_through_a_link_in_the_path_as_given() {
        use std::os::unix::fs::symlink;
        let t = tempfile::tempdir().expect("tempdir");
        let d = t.path().canonicalize().expect("canon");
        std::fs::create_dir(d.join("real")).expect("mkdir");
        std::fs::write(d.join("real/pic.png"), png()).expect("write");
        symlink(d.join("real"), d.join("dirlink")).expect("link");
        symlink(d.join("real/pic.png"), d.join("link.png")).expect("link");
        // The same picture by its real path is fine.
        strip_thumb(&d.join("real/pic.png")).expect("the real path");
        // A link in a middle component, and a link as the last one, are not followed.
        assert!(strip_thumb(&d.join("dirlink/pic.png")).is_err());
        assert!(strip_thumb(&d.join("link.png")).is_err());
    }

    #[test]
    fn a_thumb_opens_no_pipe_no_device_and_no_link() {
        use std::os::unix::fs::symlink;
        let t = tempfile::tempdir().expect("tempdir");
        let d = t.path().canonicalize().expect("canon");
        let fifo = d.join("pipe.png");
        let c = std::ffi::CString::new(fifo.to_str().expect("utf8")).expect("cstr");
        // SAFETY: `c` is a NUL-terminated path that lives through the call.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        symlink("/dev/zero", d.join("zero.png")).expect("link");
        std::fs::write(d.join("real.png"), b"x").expect("write");
        symlink(d.join("real.png"), d.join("link.png")).expect("link");
        let (tx, rx) = channel();
        let paths = [
            fifo,
            std::path::PathBuf::from("/dev/zero"),
            d.join("zero.png"),
            d.join("link.png"),
        ];
        std::thread::spawn(move || {
            for p in paths {
                let _ = tx.send(strip_thumb(&p).is_err());
            }
        });
        for _ in 0..4 {
            assert_eq!(
                rx.recv_timeout(Duration::from_secs(5)),
                Ok(true),
                "no thumb, and no hang"
            );
        }
    }

    #[test]
    fn a_full_queue_is_busy_and_the_rest_is_answered() {
        let (feed, rx) = channel();
        let pool = DecodePool::new(1, 2, feed);
        let (hold_tx, hold_rx) = channel::<()>();
        let (started_tx, started_rx) = channel::<()>();
        pool.submit(job(1, move || {
            started_tx.send(()).unwrap();
            hold_rx.recv().unwrap();
            Ok(serde_json::json!(1))
        }))
        .unwrap();
        // The worker holds job 1; two more wait; the fourth does not fit.
        started_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        pool.submit(job(2, || Ok(serde_json::json!(2)))).unwrap();
        pool.submit(job(3, || Ok(serde_json::json!(3)))).unwrap();
        let busy = pool
            .submit(job(4, || Ok(serde_json::json!(4))))
            .unwrap_err();
        assert_eq!(busy.code, error::BUSY);
        hold_tx.send(()).unwrap();
        let tickets: Vec<u64> = (0..3).map(|_| answered(&rx).0).collect();
        assert_eq!(tickets, [1, 2, 3]);
    }

    #[test]
    fn a_panic_does_not_end_the_pool() {
        let (feed, rx) = channel();
        let pool = DecodePool::new(WORKERS, 8, feed);
        for t in 1..=4u64 {
            pool.submit(job(t, move || {
                if t % 2 == 1 {
                    panic!("a decoder bug");
                }
                Ok(serde_json::json!(t))
            }))
            .unwrap();
        }
        let mut got: Vec<(u64, bool)> = (0..4)
            .map(|_| {
                let (t, a) = answered(&rx);
                (t, a.is_ok())
            })
            .collect();
        got.sort();
        assert_eq!(got, [(1, false), (2, true), (3, false), (4, true)]);
        // Both workers still work afterwards.
        pool.submit(job(5, || Ok(serde_json::json!(5)))).unwrap();
        assert_eq!(answered(&rx).0, 5);
    }

    #[test]
    fn work_for_a_client_that_left_or_timed_out_is_skipped() {
        let (feed, rx) = channel();
        let pool = DecodePool::new(1, 8, feed);
        let (hold_tx, hold_rx) = channel::<()>();
        let (started_tx, started_rx) = channel::<()>();
        pool.submit(job(1, move || {
            started_tx.send(()).unwrap();
            hold_rx.recv().unwrap();
            Ok(serde_json::json!(1))
        }))
        .unwrap();
        started_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let gone = job(2, || panic!("must not run"));
        gone.gone.store(true, Ordering::Relaxed);
        pool.submit(gone).unwrap();
        let mut late = job(3, || panic!("must not run"));
        late.deadline = Instant::now();
        pool.submit(late).unwrap();
        pool.submit(job(4, || Ok(serde_json::json!(4)))).unwrap();
        hold_tx.send(()).unwrap();
        assert_eq!(answered(&rx).0, 1);
        assert_eq!(answered(&rx).0, 4);
    }

    #[test]
    fn a_copy_is_looked_at_by_its_bytes_and_only_inside_the_media_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("media");
        std::fs::create_dir_all(dir.join("attachments")).unwrap();
        // A PNG that says it is a PDF by its name: the bytes decide.
        let png = dir.join("attachments").join("a.pdf");
        std::fs::write(&png, [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0]).unwrap();
        let r = look_at_copy(&dir, &png).unwrap();
        assert_eq!((r.mime.as_str(), r.size), ("image/png", 10));
        assert_eq!(std::path::Path::new(&r.path), png);
        // Bytes no format names.
        let odd = dir.join("attachments").join("b");
        std::fs::write(&odd, b"hello").unwrap();
        assert_eq!(
            look_at_copy(&dir, &odd).unwrap().mime,
            "application/octet-stream"
        );
        // Outside, by name, by `..` and by a link out of the directory.
        let out = tmp.path().join("outside");
        std::fs::write(&out, b"x").unwrap();
        assert_eq!(
            look_at_copy(&dir, &out).unwrap_err().code,
            error::UNAVAILABLE
        );
        let dots = dir
            .join("attachments")
            .join("..")
            .join("..")
            .join("outside");
        assert_eq!(
            look_at_copy(&dir, &dots).unwrap_err().code,
            error::UNAVAILABLE
        );
        let link = dir.join("attachments").join("l");
        std::os::unix::fs::symlink(&out, &link).unwrap();
        assert_eq!(
            look_at_copy(&dir, &link).unwrap_err().code,
            error::UNAVAILABLE
        );
        // A directory, and a copy that is gone.
        assert_eq!(
            look_at_copy(&dir, &dir.join("attachments"))
                .unwrap_err()
                .code,
            error::NOT_FOUND
        );
        assert_eq!(
            look_at_copy(&dir, &dir.join("attachments").join("zz"))
                .unwrap_err()
                .code,
            error::NOT_FOUND
        );
    }
}
