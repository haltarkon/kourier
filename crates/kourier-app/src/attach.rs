//! What the composer's file strip needs from the disk and from worker threads, toolkit-free:
//! the look at a file, the listing of a folder with the picture check of each file, and the
//! jobs that count, list and pack folders off the UI thread (`FolderJobs`).
//!
//! The strip itself and its decisions are `kourier_viewmodel::files::composer`; a front-end
//! (the Qt composer, the engine) runs the work that machine asks for with these helpers and
//! reports back through its own thread. Moved here from the Qt composer (X4c0), unchanged.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::AppHandle;
use crate::folders::{self, Cancel, FolderError, FolderSummary, Packed};

/// What a look at one path found (a link is followed: the user pointed at what it leads to).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// Its size; `None` for what is no regular file or cannot be looked at.
    pub size: Option<u64>,
    /// A file whose first bytes are those of a picture format on the decoder allow-list
    /// ([`crate::picture::Codec::sniff`]). Only such a file is later handed to a toolkit's image
    /// element as its own preview: a toolkit may pick the decoder by content, and the installed
    /// plugins include PostScript (Ghostscript) and PDF (§8.6).
    pub picture: bool,
    /// A folder. Not a file that cannot go: the composer asks what to do with it.
    pub folder: bool,
}

/// A look at `path`. Blocking (reads the metadata and the first bytes).
pub fn look(path: &Path) -> Look {
    // (Through a link: the user pointed at what it leads to.)
    let meta = std::fs::metadata(path).ok();
    let folder = meta.as_ref().is_some_and(std::fs::Metadata::is_dir);
    let size = meta.filter(std::fs::Metadata::is_file).map(|m| m.len());
    let picture = size.is_some() && crate::picture::sniff_file(path).is_some();
    Look {
        size,
        picture,
        folder,
    }
}

/// One file of a listed folder, with what the strip would otherwise look up for each.
#[derive(Clone, PartialEq, Eq)]
pub struct ListedPath {
    /// The file (personal data: never logged).
    pub path: PathBuf,
    /// Its size (the walk has it).
    pub size: u64,
    /// Whether it is a picture by content.
    pub picture: bool,
}

/// The files of a folder with the size (the walk has it) and whether each is a picture by
/// content, and what the walk left out. Blocking; stops with [`FolderError::Cancelled`].
pub fn list_with_pictures(
    path: &Path,
    cancel: &Cancel,
) -> Result<(Vec<ListedPath>, FolderSummary), FolderError> {
    let listing = folders::list(path, cancel)?;
    let summary = FolderSummary {
        files: listing.files.len() as u64,
        bytes: listing.bytes(),
        skipped: listing.skipped,
    };
    let mut files = Vec::with_capacity(listing.files.len());
    for file in listing.files {
        if cancel.is_cancelled() {
            return Err(FolderError::Cancelled);
        }
        let picture = crate::picture::sniff_file(&file.path).is_some();
        files.push(ListedPath {
            path: file.path,
            size: file.size,
            picture,
        });
    }
    Ok((files, summary))
}

/// What a folder job says to its owner. Sent through the `report` function the owner gave.
pub enum FolderEvent {
    /// The count so far (a count) or the bytes packed so far (`bytes` only, a packing).
    Progress(u64, FolderSummary),
    /// A folder was counted.
    Counted(u64, Result<FolderSummary, FolderError>),
    /// Its files were listed.
    Listed(u64, Result<(Vec<ListedPath>, FolderSummary), FolderError>),
    /// Its archive was written (at this path).
    Packed(u64, PathBuf, Result<Packed, FolderError>),
}

/// The folder work that is running off the owner's thread, by the strip entry it is for:
/// used to stop it when the entry leaves its list.
#[derive(Default)]
pub struct FolderJobs {
    jobs: HashMap<u64, Cancel>,
    check: Option<RootCheck>,
}

/// What a job asks right before it opens a folder (on its own thread): the folder it may walk,
/// usually its canonical path, or why not. The walk follows a link at the root on purpose, and
/// a folder is checked when it is added, long before the user answers its question: the check
/// is made again here, so a root swapped for a link meanwhile is refused.
pub type RootCheck = std::sync::Arc<dyn Fn(&Path) -> Result<PathBuf, FolderError> + Send + Sync>;

/// `path` as the job may walk it.
fn resolve(check: Option<&RootCheck>, path: &Path) -> Result<PathBuf, FolderError> {
    match check {
        Some(c) => c(path),
        None => Ok(path.to_path_buf()),
    }
}

impl FolderJobs {
    /// No job running.
    pub fn new() -> Self {
        Self::default()
    }

    /// No job running; every job asks `check` before it opens its folder.
    pub fn with_check(check: RootCheck) -> Self {
        Self {
            jobs: HashMap::new(),
            check: Some(check),
        }
    }

    /// The handle for entry `id`; an older job of the entry is stopped.
    fn track(&mut self, id: u64) -> Cancel {
        let cancel = Cancel::new();
        if let Some(old) = self.jobs.insert(id, cancel.clone()) {
            old.cancel();
        }
        cancel
    }

    /// Stops the jobs of these entries (they left their list).
    pub fn stop(&mut self, ids: &[u64]) {
        for id in ids {
            if let Some(cancel) = self.jobs.remove(id) {
                cancel.cancel();
            }
        }
    }

    /// An entry's job ended: forget its handle.
    pub fn done(&mut self, id: u64) {
        self.jobs.remove(&id);
    }

    /// Whether a job of `id` is tracked.
    pub fn has(&self, id: u64) -> bool {
        self.jobs.contains_key(&id)
    }

    /// Counts the folder `path` (entry `id`) on a worker thread. `report` hands each event to
    /// the owner's thread and says whether the owner is still there.
    pub fn count<R>(&mut self, app: &AppHandle, id: u64, path: PathBuf, report: R)
    where
        R: Fn(FolderEvent) -> bool + Send + Clone + 'static,
    {
        let cancel = self.track(id);
        // The app closing stops the work too (a worker thread outlives the runtime's wait).
        let closing = app.shutdown_token();
        let check = self.check.clone();
        app.runtime().spawn_blocking(move || {
            let path = match resolve(check.as_ref(), &path) {
                Ok(p) => p,
                Err(e) => {
                    let _ = report(FolderEvent::Counted(id, Err(e)));
                    return;
                }
            };
            let reporter = report.clone();
            let stop = cancel.clone();
            let mut tick = move |so_far: &FolderSummary| {
                if closing.is_cancelled() {
                    stop.cancel();
                }
                // (An owner that is gone: the job ends with its cancel or its work.)
                let _ = reporter(FolderEvent::Progress(id, *so_far));
            };
            let done = folders::summarize(&path, &cancel, &mut tick);
            if !report(FolderEvent::Counted(id, done)) {
                tracing::debug!("the composer went before a folder was looked into");
            }
        });
    }

    /// Lists the files of the folder `path` (entry `id`) on a worker thread.
    pub fn list<R>(&mut self, app: &AppHandle, id: u64, path: PathBuf, report: R)
    where
        R: Fn(FolderEvent) -> bool + Send + Clone + 'static,
    {
        let cancel = self.track(id);
        // (No shutdown check: the old listing job never made one, so a listing that runs during
        // shutdown still ends `Ok`.)
        let check = self.check.clone();
        app.runtime().spawn_blocking(move || {
            let done =
                resolve(check.as_ref(), &path).and_then(|root| list_with_pictures(&root, &cancel));
            if !report(FolderEvent::Listed(id, done)) {
                tracing::debug!("the composer went before a folder was looked into");
            }
        });
    }

    /// Packs the folders `(entry, folder, name)` as archives, one after the other, on one
    /// worker thread (they read the same disk). When `report` says the owner is gone, an
    /// archive that was written is released: nobody takes it.
    pub fn pack<R>(&mut self, app: &AppHandle, jobs: Vec<(u64, PathBuf, String)>, report: R)
    where
        R: Fn(FolderEvent) -> bool + Send + Clone + 'static,
    {
        let work: Vec<_> = jobs
            .into_iter()
            .map(|(id, path, name)| (id, path, name, self.track(id)))
            .collect();
        let handle = app.clone();
        // The app closing stops the packing too (a worker thread outlives the runtime's wait;
        // the archive store hands out no place after its wipe either).
        let closing = app.shutdown_token();
        let check = self.check.clone();
        app.runtime().spawn_blocking(move || {
            pack_all(
                work,
                &report,
                &|path| resolve(check.as_ref(), path),
                &|name| handle.reserve_archive(name),
                &|path| {
                    handle.release_pasted(path);
                },
                &|| closing.is_cancelled(),
            );
        });
    }
}

/// The worker of [`FolderJobs::pack`], with the archive store and the shutdown test as
/// arguments so a test needs no running app.
fn pack_all<R>(
    work: Vec<(u64, PathBuf, String, Cancel)>,
    report: &R,
    root_of: &dyn Fn(&Path) -> Result<PathBuf, FolderError>,
    reserve: &dyn Fn(&str) -> Result<PathBuf, FolderError>,
    release: &dyn Fn(&Path),
    closing: &dyn Fn() -> bool,
) where
    R: Fn(FolderEvent) -> bool + Clone,
{
    for (id, path, name, cancel) in work {
        if closing() {
            cancel.cancel();
        }
        let packed = match root_of(&path).and_then(|root| Ok((root, reserve(&name)?))) {
            Ok((path, dest)) => {
                let reporter = report.clone();
                let stop = cancel.clone();
                let mut progress = |done: u64, _total: u64| {
                    if closing() {
                        stop.cancel();
                    }
                    let so_far = FolderSummary {
                        bytes: done,
                        ..FolderSummary::default()
                    };
                    let _ = reporter(FolderEvent::Progress(id, so_far));
                };
                let result = folders::pack(&path, &name, &dest, &cancel, &mut progress);
                if result.is_err() {
                    // Nothing was left there: the place goes too.
                    release(&dest);
                }
                (dest, result)
            }
            Err(e) => (PathBuf::new(), Err(e)),
        };
        let late = packed.1.is_ok().then(|| packed.0.clone());
        if !report(FolderEvent::Packed(id, packed.0, packed.1))
            && let Some(path) = late
        {
            // The owner is gone (the app is closing): nobody takes the archive.
            release(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn same(p: &Path) -> Result<PathBuf, FolderError> {
        Ok(p.to_path_buf())
    }

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("kourier-attach-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_look_follows_a_link_and_sees_a_folder_a_missing_path_and_a_fifo() {
        let dir = scratch("look");
        let file = dir.join("a.txt");
        std::fs::write(&file, b"hello").unwrap();
        let sub = dir.join("sub");
        std::fs::create_dir(&sub).unwrap();
        std::os::unix::fs::symlink(&file, dir.join("to-file")).unwrap();
        std::os::unix::fs::symlink(&sub, dir.join("to-folder")).unwrap();
        let fifo = dir.join("pipe");
        let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);

        let plain = look(&file);
        assert_eq!(
            (plain.size, plain.folder, plain.picture),
            (Some(5), false, false)
        );
        assert_eq!(look(&dir.join("to-file")), plain, "through the link");
        let folder = look(&dir.join("to-folder"));
        assert!(folder.folder && folder.size.is_none() && !folder.picture);
        assert_eq!(look(&dir.join("missing")), Look::default());
        let pipe = look(&fifo);
        assert!(
            pipe.size.is_none() && !pipe.folder && !pipe.picture,
            "no regular file"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_listed_folder_has_the_size_and_picture_check_of_each_file() {
        let dir = scratch("list");
        // The first bytes of a PNG.
        let png: &[u8] = &[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0];
        std::fs::write(dir.join("p.png"), png).unwrap();
        std::fs::write(dir.join("t.txt"), b"abc").unwrap();
        let (files, summary) = list_with_pictures(&dir, &Cancel::new()).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(summary.files, 2);
        assert_eq!(summary.bytes, png.len() as u64 + 3);
        let by = |n: &str| files.iter().find(|f| f.path.ends_with(n)).unwrap().clone();
        assert!(by("p.png").picture && !by("t.txt").picture);
        assert_eq!(by("t.txt").size, 3);
        let stopped = Cancel::new();
        stopped.cancel();
        assert!(matches!(
            list_with_pictures(&dir, &stopped),
            Err(FolderError::Cancelled)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_pack_whose_owner_is_gone_leaves_no_archive() {
        let dir = scratch("pack");
        let folder = dir.join("Docs");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("a.txt"), b"abc").unwrap();
        let store = dir.join("store");
        std::fs::create_dir(&store).unwrap();
        let released = RefCell::new(Vec::<PathBuf>::new());
        let reserve = |name: &str| Ok(store.join(format!("{name}.zip")));
        let release = |p: &Path| {
            released.borrow_mut().push(p.to_path_buf());
            let _ = std::fs::remove_file(p);
        };
        let work = |cancel: Cancel| vec![(1, folder.clone(), "Docs".to_owned(), cancel)];

        // The owner is gone: the archive that was written is released, nothing stays.
        let seen = RefCell::new(0usize);
        let gone = |ev: FolderEvent| {
            if matches!(ev, FolderEvent::Packed(..)) {
                *seen.borrow_mut() += 1;
                return false;
            }
            true
        };
        pack_all(
            work(Cancel::new()),
            &gone,
            &same,
            &reserve,
            &release,
            &|| false,
        );
        assert_eq!(*seen.borrow(), 1);
        assert_eq!(released.borrow().len(), 1, "the late archive is released");
        assert!(!store.join("Docs.zip").exists(), "no archive left behind");

        // The owner is there: it takes the archive, nothing is released.
        released.borrow_mut().clear();
        let ok = |ev: FolderEvent| {
            if let FolderEvent::Packed(_, path, result) = &ev {
                assert!(result.is_ok() && path.exists());
            }
            true
        };
        pack_all(work(Cancel::new()), &ok, &same, &reserve, &release, &|| {
            false
        });
        assert!(released.borrow().is_empty());
        assert!(store.join("Docs.zip").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_root_the_check_refuses_is_never_packed_and_no_place_is_reserved() {
        let dir = scratch("packcheck");
        let folder = dir.join("Docs");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("a.txt"), b"abc").unwrap();
        let reserved = RefCell::new(0usize);
        let reserve = |name: &str| {
            *reserved.borrow_mut() += 1;
            Ok(dir.join(format!("{name}.zip")))
        };
        let release = |_: &Path| {};
        let refuse = |_: &Path| Err(FolderError::Io(std::io::ErrorKind::PermissionDenied));
        let seen = RefCell::new(None);
        let sink = |ev: FolderEvent| {
            if let FolderEvent::Packed(_, _, r) = ev {
                *seen.borrow_mut() = Some(r.is_err());
            }
            true
        };
        let work = vec![(1, folder.clone(), "Docs".to_owned(), Cancel::new())];
        pack_all(work, &sink, &refuse, &reserve, &release, &|| false);
        assert_eq!(*seen.borrow(), Some(true), "the packing failed");
        assert_eq!(*reserved.borrow(), 0);
        assert!(!dir.join("Docs.zip").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stopped_entry_cancels_only_its_own_job_and_a_newer_job_replaces_the_old() {
        let mut jobs = FolderJobs::new();
        let one = jobs.track(1);
        let two = jobs.track(2);
        jobs.stop(&[1]);
        assert!(one.is_cancelled() && !jobs.has(1));
        assert!(!two.is_cancelled() && jobs.has(2));
        let newer = jobs.track(2);
        assert!(
            two.is_cancelled(),
            "a newer job of the entry stops the older one"
        );
        assert!(!newer.is_cancelled() && jobs.has(2));
        jobs.done(2);
        assert!(
            !jobs.has(2) && !newer.is_cancelled(),
            "an ended job is forgotten, not cancelled"
        );
    }

    #[test]
    fn a_failed_pack_releases_its_place() {
        let dir = scratch("packfail");
        let released = RefCell::new(Vec::<PathBuf>::new());
        let reserve = |name: &str| Ok(dir.join(format!("{name}.zip")));
        let release = |p: &Path| released.borrow_mut().push(p.to_path_buf());
        let cancel = Cancel::new();
        cancel.cancel();
        let work = vec![(7, dir.join("nothing"), "Nothing".to_owned(), cancel)];
        let events = RefCell::new(Vec::new());
        let sink = |ev: FolderEvent| {
            if let FolderEvent::Packed(id, _, r) = ev {
                events.borrow_mut().push((id, r.is_err()));
            }
            true
        };
        pack_all(work, &sink, &same, &reserve, &release, &|| false);
        assert_eq!(*events.borrow(), vec![(7, true)]);
        assert_eq!(*released.borrow(), vec![dir.join("Nothing.zip")]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
