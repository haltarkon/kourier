//! One locked run: the video on standard input, bytes out of standard output, a deadline.

use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::os::fd::AsRawFd as _;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use zeroize::Zeroizing;

use crate::Error;
use crate::sandbox::Sandbox;

/// Runs at once in this process: each one may take gigabytes.
pub(crate) const MAX_RUNS: usize = 2;
static RUNNING: Mutex<usize> = Mutex::new(0);
static FREED: Condvar = Condvar::new();

/// One of the [`MAX_RUNS`] places; given back when dropped.
pub(crate) struct Place(());

impl Place {
    /// Waits for a place. The wait is not part of a run's time.
    pub(crate) fn take() -> Self {
        let mut running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
        while *running >= MAX_RUNS {
            running = FREED.wait(running).unwrap_or_else(PoisonError::into_inner);
        }
        *running += 1;
        Self(())
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        *RUNNING.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        FREED.notify_one();
    }
}

/// What a run gave.
pub(crate) struct Output {
    /// The program ended well.
    pub success: bool,
    /// Its standard output: pixels of a private video, so wiped when dropped.
    pub stdout: Zeroizing<Vec<u8>>,
}

/// Runs `program` with `args` inside the lock, `input` (read from its start) as standard input.
/// Nothing it writes to standard error is kept: its messages quote the file's metadata. More than
/// `limit` bytes of output, or more than `timeout`, ends it.
pub(crate) fn run(
    program: &Path,
    args: &[String],
    input: Option<&mut File>,
    limit: usize,
    timeout: Duration,
) -> Result<Output, Error> {
    let mut command = Command::new(program);
    command
        .args(args)
        .env_clear()
        .env("LC_ALL", "C")
        .current_dir("/")
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    match input {
        Some(file) => {
            file.seek(SeekFrom::Start(0))?;
            command.stdin(Stdio::from(file.try_clone()?));
        }
        None => {
            command.stdin(Stdio::null());
        }
    }
    Sandbox::new(program)?.apply(&mut command);
    let _place = Place::take();
    let deadline = Instant::now() + timeout;
    let mut child = command.spawn()?;
    // The command holds this side's copy of the input.
    drop(command);
    let result = collect(&mut child, limit, deadline);
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

fn collect(child: &mut Child, limit: usize, deadline: Instant) -> Result<Output, Error> {
    let mut pipe = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
    // Reserved at once: a buffer that grows would leave copies of the pixels behind.
    let mut out = Zeroizing::new(Vec::with_capacity(limit));
    let mut chunk = Zeroizing::new([0u8; 64 * 1024]);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Error::Timeout);
        }
        let mut ready = libc::pollfd {
            fd: pipe.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        let wait = i32::try_from(left.as_millis().max(1)).unwrap_or(i32::MAX);
        // SAFETY: one `pollfd` of an open descriptor.
        match unsafe { libc::poll(&mut ready, 1, wait) } {
            0 => continue,
            n if n < 0 => {
                let error = io::Error::last_os_error();
                if error.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(error.into());
            }
            _ => {}
        }
        let got = pipe.read(&mut chunk[..])?;
        if got == 0 {
            break;
        }
        if got > limit - out.len() {
            return Err(Error::NotAVideo);
        }
        out.extend_from_slice(&chunk[..got]);
    }
    // The output is closed; the process usually ends right after.
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Output {
                success: status.success(),
                stdout: out,
            });
        }
        if Instant::now() >= deadline {
            return Err(Error::Timeout);
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}
