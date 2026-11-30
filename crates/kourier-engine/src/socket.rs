//! The private socket: `$XDG_RUNTIME_DIR/kourier-vscode/engine.sock`, mode 0600 in a directory
//! of mode 0700 owned by us, and a lock beside it (`engine.sock.lock`, `flock`) so that one
//! engine serves one socket: a second one finds the lock held and exits.
//!
//! A restart (X4d) keeps the lock across the `exec`: the old engine removes the socket file,
//! clears the close-on-exec flag of the lock's descriptor alone ([`Bound::keep_lock_across_exec`];
//! the listener stays close-on-exec) and execs; the new process finds that descriptor
//! ([`inherited_lock`]) and binds the same path. In the gap a client finds no socket (its
//! connect is refused) and a second engine finds the lock held (it exits 3).

use std::fs::{self, File, OpenOptions};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

/// The socket's directory under `$XDG_RUNTIME_DIR`.
pub const DIR: &str = "kourier-vscode";
/// The socket's name.
pub const NAME: &str = "engine.sock";

/// Why the socket cannot be served.
#[derive(Debug)]
pub enum BindError {
    /// Another engine holds the lock of this socket.
    Running,
    /// `$XDG_RUNTIME_DIR` is not set (and no `--socket` was given).
    NoRuntimeDir,
    /// The directory belongs to someone else.
    NotOurs(PathBuf),
    /// A file operation failed.
    Io(&'static str, std::io::Error),
}

impl std::fmt::Display for BindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Running => f.write_str("already running"),
            Self::NoRuntimeDir => f.write_str("XDG_RUNTIME_DIR is not set; pass --socket"),
            Self::NotOurs(p) => write!(f, "{} belongs to another user", p.display()),
            Self::Io(what, e) => write!(f, "{what}: {e}"),
        }
    }
}

/// The default socket path.
pub fn default_path() -> Result<PathBuf, BindError> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|d| !d.is_empty())
        .ok_or(BindError::NoRuntimeDir)?;
    Ok(PathBuf::from(dir).join(DIR).join(NAME))
}

/// A bound socket and its lock (held while this lives).
pub struct Bound {
    /// The listener.
    pub listener: UnixListener,
    /// The socket's path (removed by [`Bound::remove`]).
    pub path: PathBuf,
    lock: File,
    /// The lock came from the process that restarted into this one (it is logged once the
    /// log is up: `bind` runs before the app starts it).
    pub adopted: bool,
}

impl Bound {
    /// Removes the socket file, while the lock is still held (so no other engine has bound it).
    pub fn remove(&self) {
        let _ = fs::remove_file(&self.path);
    }

    /// Lets the lock's descriptor (and so the lock) survive an `exec`: the new engine of a
    /// restart takes it over ([`inherited_lock`]). Only this descriptor: the listener and
    /// every other descriptor stay close-on-exec.
    pub fn keep_lock_across_exec(&self) -> std::io::Result<()> {
        set_cloexec(self.lock.as_raw_fd(), false)
    }
}

/// Sets or clears `FD_CLOEXEC` on `fd`.
fn set_cloexec(fd: libc::c_int, on: bool) -> std::io::Result<()> {
    // SAFETY: F_GETFD and F_SETFD only read and write the descriptor's flags.
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let flags = if on {
            flags | libc::FD_CLOEXEC
        } else {
            flags & !libc::FD_CLOEXEC
        };
        if libc::fcntl(fd, libc::F_SETFD, flags) < 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// The lock a restarting engine handed over: a descriptor of this process WITHOUT close-on-exec
/// that is the lock file at `lock_path` (same device and inode) and whose lock is ours (a
/// non-blocking `flock` on it succeeds: the lock belongs to the open file description the old
/// process held). It is made close-on-exec again and owned. `None` on a fresh start.
fn inherited_lock(lock_path: &Path) -> Option<File> {
    let want = fs::metadata(lock_path).ok()?;
    for entry in fs::read_dir("/proc/self/fd").ok()?.flatten() {
        let Some(fd) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<libc::c_int>().ok())
        else {
            continue;
        };
        // SAFETY: F_GETFD only reads the flags; a descriptor that closed meanwhile fails.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        if flags < 0 || flags & libc::FD_CLOEXEC != 0 {
            continue;
        }
        // SAFETY: an all-zero stat is a valid value; fstat writes it for an open descriptor.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(fd, &mut st) } != 0
            || st.st_dev != want.dev()
            || st.st_ino != want.ino()
        {
            continue;
        }
        // SAFETY: the descriptor is open; LOCK_NB never blocks.
        if unsafe { libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            continue;
        }
        if set_cloexec(fd, true).is_err() {
            continue;
        }
        // SAFETY: the descriptor is open, inherited across the exec and owned by nothing else
        // in this process (nothing opened it here); the File closes it.
        return Some(unsafe { File::from_raw_fd(fd) });
    }
    None
}

/// Takes the lock and binds `path`.
pub fn bind(path: &Path) -> Result<Bound, BindError> {
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| BindError::Io("create the socket directory", e))?;
    let meta = fs::metadata(dir).map_err(|e| BindError::Io("read the socket directory", e))?;
    // SAFETY: getuid has no preconditions.
    if meta.uid() != unsafe { libc::getuid() } {
        return Err(BindError::NotOurs(dir.to_owned()));
    }
    if meta.mode() & 0o777 != 0o700 {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .map_err(|e| BindError::Io("make the socket directory private", e))?;
    }
    let mut lock_name = path.file_name().unwrap_or_default().to_owned();
    lock_name.push(".lock");
    let lock_path = dir.join(lock_name);
    // A restart's new process holds the lock already (the old one kept it across the exec).
    let mut adopted = false;
    let lock = match inherited_lock(&lock_path) {
        Some(lock) => {
            adopted = true;
            lock
        }
        None => {
            let lock = OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .mode(0o600)
                .open(&lock_path)
                .map_err(|e| BindError::Io("open the lock", e))?;
            // SAFETY: the descriptor is open for the call.
            if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
                let e = std::io::Error::last_os_error();
                return Err(if e.raw_os_error() == Some(libc::EWOULDBLOCK) {
                    BindError::Running
                } else {
                    BindError::Io("take the lock", e)
                });
            }
            lock
        }
    };
    // We hold the lock: a socket file there is a dead engine's.
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(BindError::Io("remove a stale socket", e)),
    }
    let listener = UnixListener::bind(path).map_err(|e| BindError::Io("bind the socket", e))?;
    // The directory is 0700 already: nobody else could reach the socket before this.
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|e| BindError::Io("make the socket private", e))?;
    Ok(Bound {
        listener,
        path: path.to_owned(),
        lock,
        adopted,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_is_private_and_held_once() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("run").join("engine.sock");
        let bound = bind(&path).unwrap();
        let dir_mode = fs::metadata(path.parent().unwrap()).unwrap().mode() & 0o777;
        let sock_mode = fs::metadata(&path).unwrap().mode() & 0o777;
        assert_eq!((dir_mode, sock_mode), (0o700, 0o600));
        assert!(matches!(bind(&path), Err(BindError::Running)));
        bound.remove();
        drop(bound);
        // A stale socket file of a dead engine is replaced.
        let again = bind(&path).unwrap();
        drop(again);
        let stale = bind(&path).unwrap();
        assert!(path.exists());
        drop(stale);
    }

    /// The lock of a restart: kept across the exec (here: the descriptor's close-on-exec flag
    /// cleared and the `Bound` forgotten, as an exec forgets it), the next bind takes it over and
    /// makes it close-on-exec again; another engine still finds it held. Without the flag cleared
    /// nothing is taken over (a fresh start's descriptors are never adopted).
    #[test]
    fn a_restart_takes_the_lock_over() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("run").join("engine.sock");
        let old = bind(&path).unwrap();
        let fd = old.lock.as_raw_fd();
        old.remove();
        // Not handed over: a bind finds the lock held.
        assert!(matches!(bind(&path), Err(BindError::Running)));
        old.keep_lock_across_exec().unwrap();
        let Bound { listener, lock, .. } = old;
        drop(listener);
        std::mem::forget(lock);
        let new = bind(&path).expect("the kept lock is taken over");
        assert!(new.adopted, "said to be taken over");
        assert_eq!(new.lock.as_raw_fd(), fd, "the same descriptor");
        // SAFETY: F_GETFD only reads the flags of an open descriptor.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        assert_ne!(flags & libc::FD_CLOEXEC, 0, "close-on-exec again");
        assert!(path.exists());
        assert!(matches!(bind(&path), Err(BindError::Running)));
        drop(new);
        drop(bind(&path).expect("free after the new engine"));
    }

    #[test]
    fn a_wide_directory_is_made_private() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("wide");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let _b = bind(&dir.join("engine.sock")).unwrap();
        assert_eq!(fs::metadata(&dir).unwrap().mode() & 0o777, 0o700);
    }
}
