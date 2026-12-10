//! What a run cannot do. Each refusal has a control: the same line succeeds without the lock.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::{Error, run, sandbox};

const SHELL: &str = "/bin/bash";

fn shell() -> PathBuf {
    Path::new(SHELL).canonicalize().expect("bash")
}

/// `script` under the lock: whether it succeeded and what it printed.
fn locked(script: &str) -> (bool, String) {
    let args = ["-c".to_owned(), script.to_owned()];
    let out = run::run(&shell(), &args, None, 4096, Duration::from_secs(10)).expect("a run");
    (
        out.success,
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

/// `script` without it.
fn open(script: &str) -> bool {
    Command::new(shell())
        .args(["-c", script])
        .env_clear()
        .status()
        .expect("a run")
        .success()
}

#[test]
fn the_kernel_here_can_hold_the_lock() {
    assert!(sandbox::supported(), "Landlock ABI 3 or later");
    assert!(locked("exit 0").0, "a program of the system runs");
}

#[test]
fn a_file_of_the_user_cannot_be_read_or_changed() {
    let dir = tempfile::tempdir().expect("a folder");
    let secret = dir.path().join("secret");
    std::fs::write(&secret, "a key\n").expect("written");
    let secret = secret.display();
    let read = format!("read -r line < '{secret}' && echo \"$line\"");
    assert!(open(&read), "the control reads it");
    let (ok, said) = locked(&read);
    assert!(!ok);
    assert_eq!(said, "");

    let made = dir.path().join("made");
    let write = format!("echo x > '{}'", made.display());
    assert!(!locked(&write).0);
    assert!(!made.exists());
    assert!(open(&write), "the control writes it");
    assert!(!locked(&format!("echo y > '{secret}'")).0);
    assert!(!locked(&format!("echo y >> '{secret}'")).0);
    assert_eq!(
        std::fs::read_to_string(dir.path().join("secret")).expect("read"),
        "a key\n"
    );
    // Outside the folders of programs there is nothing to read, settings of the system included.
    assert!(open("read -r line < /etc/passwd"));
    assert!(!locked("read -r line < /etc/passwd").0);
}

#[test]
fn there_is_no_network() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().expect("an address").port();
    listener.set_nonblocking(true).expect("nonblocking");
    let dial = format!("exec 3<>/dev/tcp/127.0.0.1/{port}");
    assert!(!locked(&dial).0);
    assert!(listener.accept().is_err(), "nobody connected");
    assert!(open(&dial), "the control connects");
    assert!(listener.accept().is_ok());
}

#[test]
fn a_run_ends_at_its_deadline_and_at_its_limit() {
    let started = Instant::now();
    let args = ["-c".to_owned(), "while :; do :; done".to_owned()];
    let spin = run::run(&shell(), &args, None, 16, Duration::from_millis(300));
    assert!(matches!(spin, Err(Error::Timeout)));
    assert!(started.elapsed() < Duration::from_secs(5));
    let args = [
        "-c".to_owned(),
        "while :; do echo xxxxxxxx; done".to_owned(),
    ];
    let flood = run::run(&shell(), &args, None, 64, Duration::from_secs(10));
    assert!(matches!(flood, Err(Error::NotAVideo)));
}

#[test]
fn nothing_of_the_environment_goes_in() {
    let (ok, said) = locked("echo \"[$HOME][$DBUS_SESSION_BUS_ADDRESS][$XDG_RUNTIME_DIR]\"");
    assert!(ok);
    assert_eq!(said.trim(), "[][][]");
}

#[test]
fn no_socket_of_any_kind_can_be_made() {
    // A local socket is the way to D-Bus, so to the key ring, and to the display.
    let python = Path::new("/usr/bin/python3");
    let Ok(python) = python.canonicalize() else {
        eprintln!("skipped: no python3 to ask for sockets with");
        return;
    };
    let script = "\
import socket
for family, kind in ((socket.AF_UNIX, socket.SOCK_STREAM), (socket.AF_INET, socket.SOCK_DGRAM),
                     (socket.AF_NETLINK, socket.SOCK_RAW)):
    try:
        socket.socket(family, kind)
        print('made')
    except PermissionError:
        print('refused')
";
    let args = ["-I", "-c", script].map(str::to_owned);
    let out = run::run(&python, &args, None, 4096, Duration::from_secs(10)).expect("a run");
    assert!(out.success);
    assert_eq!(&out.stdout[..], b"refused\nrefused\nrefused\n");
    let control = Command::new(&python)
        .args(["-I", "-c", script])
        .env_clear()
        .output()
        .expect("a run");
    assert_eq!(control.stdout, b"made\nmade\nmade\n");
}

/// Threads and a signal to itself, then what reaches past the run: each line says whether it did.
const REACHING: &str = "\
import ctypes, fcntl, os, resource, signal, threading
def tried(call):
    try:
        call()
        print('done', flush=True)
    except PermissionError:
        print('refused', flush=True)
def fork():
    child = os.fork()
    if child == 0:
        os._exit(0)
    os.waitpid(child, 0)
def forget_the_parent():
    if ctypes.CDLL(None).prctl(1, 0, 0, 0, 0) != 0:
        raise PermissionError
thread = threading.Thread(target=lambda: print('thread', flush=True))
thread.start()
thread.join()
signal.signal(signal.SIGUSR1, lambda *_: print('own signal', flush=True))
signal.raise_signal(signal.SIGUSR1)
other = os.getppid()
tried(fork)
tried(lambda: os.kill(other, 0))
tried(lambda: resource.prlimit(other, resource.RLIMIT_CPU))
tried(lambda: os.setpriority(os.PRIO_PROCESS, other, os.getpriority(os.PRIO_PROCESS, other)))
tried(lambda: os.sched_setaffinity(other, os.sched_getaffinity(other)))
tried(lambda: fcntl.fcntl(os.pipe()[0], fcntl.F_SETOWN, other))
tried(forget_the_parent)
";

#[test]
fn nothing_outside_the_run_can_be_started_signalled_or_limited() {
    let Ok(python) = Path::new("/usr/bin/python3").canonicalize() else {
        eprintln!("skipped: no python3 to try the calls with");
        return;
    };
    let args = ["-I", "-c", REACHING].map(str::to_owned);
    let out = run::run(&python, &args, None, 4096, Duration::from_secs(10)).expect("a run");
    let said = |what: &str| format!("thread\nown signal\n{}", format!("{what}\n").repeat(7));
    assert_eq!(String::from_utf8_lossy(&out.stdout), said("refused"));
    assert!(out.success);
    let control = Command::new(&python)
        .args(["-I", "-c", REACHING])
        .env_clear()
        .output()
        .expect("a run");
    assert_eq!(String::from_utf8_lossy(&control.stdout), said("done"));
}

#[test]
fn only_so_many_runs_go_at_once() {
    let held: Vec<_> = (0..run::MAX_RUNS).map(|_| run::Place::take()).collect();
    let (told, hear) = std::sync::mpsc::channel();
    let waiting = std::thread::spawn(move || {
        let _place = run::Place::take();
        told.send(()).expect("told");
    });
    assert!(hear.recv_timeout(Duration::from_millis(200)).is_err());
    drop(held);
    hear.recv_timeout(Duration::from_secs(5)).expect("its turn");
    waiting.join().expect("ended");
}
