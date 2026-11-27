//! The private socket: `$XDG_RUNTIME_DIR/kourier-vscode/engine.sock`, mode 0600 in a directory
//! of mode 0700 owned by us, and a lock beside it (`engine.sock.lock`, `flock`) so that one
//! engine serves one socket: a second one finds the lock held and exits.

use std::fs::{self, File, OpenOptions};
use std::os::fd::AsRawFd;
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
    _lock: File,
}

impl Bound {
    /// Removes the socket file, while the lock is still held (so no other engine has bound it).
    pub fn remove(&self) {
        let _ = fs::remove_file(&self.path);
    }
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
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(dir.join(lock_name))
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
        _lock: lock,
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
