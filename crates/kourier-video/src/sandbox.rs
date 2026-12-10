//! What ffmpeg and ffprobe may do, which is almost nothing: a video from the network is read by a
//! large C code base, so a bug there must reach neither the files, the keys nor the network.
//!
//! The parent makes the Landlock ruleset and the seccomp program; the child applies them between
//! `fork` and `exec` (only async-signal-safe calls there, no allocation). Inside:
//!
//! - files: the system's programs and libraries can be read and run, nothing else can be opened,
//!   nothing can be written, made, removed or truncated (Landlock, ABI 3 or later);
//! - network: no socket of any family can be made (seccomp), and Landlock refuses TCP from ABI 4;
//!   with no socket there is no D-Bus, so no Secret Service, and no display server;
//! - other processes and the kernel: no new process (threads only), no signal, limit or priority
//!   of another one, no `ptrace` or memory of another process, no kernel keyring, no namespaces,
//!   no SysV or POSIX queues, semaphores or shared memory, no change of a file's mode, owner,
//!   times or attributes;
//! - limits: memory, CPU time, descriptors, no core file, no file written (`RLIMIT_FSIZE` 0), low
//!   priority, and it dies with Kourier.
//!
//! What stays: `stat` answers for any path (Landlock does not cover it), with no way to send the
//! answer anywhere but into the frame.
//!
//! A kernel without this (Landlock ABI below 3, Linux 6.2) gets no video previews: ffmpeg is never
//! run without the lock.

use std::ffi::CString;
use std::io;
use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::Path;
use std::process::Command;

/// The first Landlock ABI that can refuse a truncation.
const MIN_ABI: libc::c_long = 3;
/// The first ABI with TCP rules, device `ioctl` rules and scopes.
const NET_ABI: libc::c_long = 4;
const IOCTL_DEV_ABI: libc::c_long = 5;
const SCOPE_ABI: libc::c_long = 6;

const CREATE_RULESET_VERSION: u32 = 1;
const RULE_PATH_BENEATH: libc::c_int = 1;

const FS_EXECUTE: u64 = 1 << 0;
const FS_WRITE_FILE: u64 = 1 << 1;
const FS_READ_FILE: u64 = 1 << 2;
const FS_READ_DIR: u64 = 1 << 3;
/// Bits 0-14 (ABI 3), bit 15 is `IOCTL_DEV` (ABI 5).
const FS_ABI3: u64 = (1 << 15) - 1;
const FS_IOCTL_DEV: u64 = 1 << 15;

/// Where programs and libraries live; each is optional.
const SYSTEM_DIRS: &[&str] = &[
    "/usr",
    "/lib",
    "/lib32",
    "/lib64",
    "/nix/store",
    "/gnu/store",
    "/app",
];
/// Single files the loader and libraries open; each is optional.
const SYSTEM_FILES: &[(&str, u64)] = &[
    ("/etc/ld.so.cache", FS_READ_FILE),
    ("/etc/ld.so.preload", FS_READ_FILE),
    ("/dev/null", FS_READ_FILE | FS_WRITE_FILE),
    ("/dev/urandom", FS_READ_FILE),
];

/// Address space of one run: the libraries, plus the frames of a very large video.
const LIMIT_ADDRESS: u64 = 4 << 30;
/// Memory the run may allocate.
const LIMIT_DATA: u64 = 2 << 30;
/// CPU seconds of one run.
const LIMIT_CPU: u64 = 20;
const LIMIT_FILES: u64 = 64;

#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
    handled_access_net: u64,
    scoped: u64,
}

/// The kernel's struct is packed.
#[repr(C, packed)]
struct PathBeneathAttr {
    allowed_access: u64,
    parent_fd: i32,
}

fn abi() -> libc::c_long {
    // SAFETY: with a null attribute and the version flag the call only reports a number.
    unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::null::<u8>(),
            0usize,
            CREATE_RULESET_VERSION,
        )
    }
}

/// Whether this kernel can hold the lock.
pub(crate) fn supported() -> bool {
    abi() >= MIN_ABI && !deny_list().is_empty()
}

/// The lock of one run.
pub(crate) struct Sandbox {
    ruleset: OwnedFd,
    filter: Vec<libc::sock_filter>,
    /// Where `filter` names the process itself.
    own: usize,
}

impl Sandbox {
    /// A lock under which `program` and the system's libraries can run.
    pub(crate) fn new(program: &Path) -> io::Result<Self> {
        let abi = abi();
        if abi < MIN_ABI || deny_list().is_empty() {
            return Err(io::Error::from(io::ErrorKind::Unsupported));
        }
        let attr = RulesetAttr {
            handled_access_fs: if abi >= IOCTL_DEV_ABI {
                FS_ABI3 | FS_IOCTL_DEV
            } else {
                FS_ABI3
            },
            // Bind and connect; no rule allows a port.
            handled_access_net: if abi >= NET_ABI { 3 } else { 0 },
            // Abstract UNIX sockets and signals to processes outside.
            scoped: if abi >= SCOPE_ABI { 3 } else { 0 },
        };
        let size = if abi >= SCOPE_ABI {
            size_of::<RulesetAttr>()
        } else if abi >= NET_ABI {
            2 * size_of::<u64>()
        } else {
            size_of::<u64>()
        };
        // SAFETY: `attr` lives across the call and `size` is not larger than it.
        let fd = unsafe {
            libc::syscall(
                libc::SYS_landlock_create_ruleset,
                &attr as *const RulesetAttr,
                size,
                0u32,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a new descriptor that nothing else owns (the kernel makes it close-on-exec).
        let ruleset = unsafe { OwnedFd::from_raw_fd(fd as libc::c_int) };
        let read_run = FS_EXECUTE | FS_READ_FILE | FS_READ_DIR;
        for dir in SYSTEM_DIRS {
            allow(&ruleset, Path::new(dir), read_run, true)?;
        }
        for (file, rights) in SYSTEM_FILES {
            allow(&ruleset, Path::new(file), *rights, false)?;
        }
        // The program itself, when it is installed somewhere else: that one file only.
        allow(&ruleset, program, FS_EXECUTE | FS_READ_FILE, false)?;
        let (filter, own) = filter();
        Ok(Self {
            ruleset,
            filter,
            own,
        })
    }

    /// Makes `command` start inside the lock. A lock that cannot be applied fails the start.
    pub(crate) fn apply(self, command: &mut Command) {
        let Self {
            ruleset,
            mut filter,
            own,
        } = self;
        // SAFETY: the closure runs in the child between fork and exec; it makes system calls
        // only, on data prepared here, and allocates nothing.
        unsafe {
            command.pre_exec(move || {
                limit()?;
                // The id stays the same through `exec`.
                if let Some(op) = filter.get_mut(own) {
                    op.k = libc::getpid() as u32;
                }
                restrict(ruleset.as_raw_fd(), &filter)
            });
        }
    }
}

/// Adds a rule for what is at `path`; a path that is not there is skipped. `directory` says what
/// is expected: a file where a directory is expected (or the reverse) gets no rule, so a rule for
/// one file never opens a tree.
fn allow(ruleset: &OwnedFd, path: &Path, rights: u64, directory: bool) -> io::Result<()> {
    let Ok(name) = CString::new(path.as_os_str().as_bytes()) else {
        return Ok(());
    };
    // SAFETY: a NUL-terminated path; open answers a new descriptor or -1.
    let fd = unsafe { libc::open(name.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    if fd < 0 {
        return Ok(());
    }
    // SAFETY: a new descriptor that nothing else owns.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    // SAFETY: fstat fills `st` for a descriptor of this process.
    let kind = unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        if libc::fstat(fd.as_raw_fd(), &mut st) != 0 {
            return Ok(());
        }
        st.st_mode & libc::S_IFMT
    };
    let expected = if directory {
        kind == libc::S_IFDIR
    } else {
        kind == libc::S_IFREG || kind == libc::S_IFCHR
    };
    if !expected {
        return Ok(());
    }
    let rule = PathBeneathAttr {
        allowed_access: rights,
        parent_fd: fd.as_raw_fd(),
    };
    // SAFETY: `rule` and both descriptors live across the call.
    let added = unsafe {
        libc::syscall(
            libc::SYS_landlock_add_rule,
            ruleset.as_raw_fd(),
            RULE_PATH_BENEATH,
            &rule as *const PathBeneathAttr,
            0u32,
        )
    };
    if added != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn check(result: libc::c_long) -> io::Result<()> {
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Limits and manners of the child.
fn limit() -> io::Result<()> {
    // SAFETY: system calls with integer arguments and a local struct.
    unsafe {
        check(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL).into())?;
        // Best effort: a lower priority than the window's.
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
        for (what, value) in [
            (libc::RLIMIT_AS, LIMIT_ADDRESS),
            (libc::RLIMIT_DATA, LIMIT_DATA),
            (libc::RLIMIT_CPU, LIMIT_CPU),
            (libc::RLIMIT_FSIZE, 0),
            (libc::RLIMIT_NOFILE, LIMIT_FILES),
            (libc::RLIMIT_CORE, 0),
        ] {
            let mut now: libc::rlimit = std::mem::zeroed();
            check(libc::getrlimit(what, &mut now).into())?;
            // Never above what the parent itself may have (that would be refused).
            let value = (value as libc::rlim_t).min(now.rlim_max);
            let new = libc::rlimit {
                rlim_cur: value,
                rlim_max: value,
            };
            check(libc::setrlimit(what, &new).into())?;
        }
        // Whatever else this process has open stays behind at exec.
        check(libc::syscall(
            libc::SYS_close_range,
            3u32,
            u32::MAX,
            libc::CLOSE_RANGE_CLOEXEC,
        ))
    }
}

fn restrict(ruleset: libc::c_int, filter: &[libc::sock_filter]) -> io::Result<()> {
    let program = libc::sock_fprog {
        len: filter.len() as u16,
        filter: filter.as_ptr().cast_mut(),
    };
    // SAFETY: integer arguments, and a program the kernel copies before it returns.
    unsafe {
        check(libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0).into())?;
        check(libc::syscall(
            libc::SYS_landlock_restrict_self,
            ruleset,
            0u32,
        ))?;
        check(libc::syscall(
            libc::SYS_seccomp,
            libc::SECCOMP_SET_MODE_FILTER,
            0u32,
            &program as *const libc::sock_fprog,
        ))
    }
}

#[cfg(target_arch = "x86_64")]
const AUDIT_ARCH: u32 = 0xc000_003e;
#[cfg(target_arch = "aarch64")]
const AUDIT_ARCH: u32 = 0xc000_00b7;
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const AUDIT_ARCH: u32 = 0;
/// x32's call numbers (no x86-64 or aarch64 call comes near this bit).
const X32_BIT: u32 = 0x4000_0000;

/// The calls answered `EPERM`. Empty on an architecture this was not written for, which turns
/// the previews off there.
fn deny_list() -> Vec<u32> {
    if AUDIT_ARCH == 0 {
        return Vec::new();
    }
    let mut calls: Vec<libc::c_long> = vec![
        // No socket of any family, and no way to make one behind the filter's back.
        libc::SYS_socket,
        libc::SYS_socketpair,
        libc::SYS_connect,
        libc::SYS_io_uring_setup,
        // Other processes.
        libc::SYS_ptrace,
        libc::SYS_process_vm_readv,
        libc::SYS_process_vm_writev,
        libc::SYS_pidfd_getfd,
        // The kernel's keyring, namespaces and other large surfaces.
        libc::SYS_keyctl,
        libc::SYS_add_key,
        libc::SYS_request_key,
        libc::SYS_unshare,
        libc::SYS_setns,
        libc::SYS_bpf,
        libc::SYS_perf_event_open,
        libc::SYS_userfaultfd,
        // Shared memory of other programs (the display's pictures).
        libc::SYS_shmget,
        libc::SYS_shmat,
        libc::SYS_shmctl,
        libc::SYS_msgget,
        libc::SYS_semget,
        // The queues and semaphores of other programs, made or not.
        libc::SYS_msgsnd,
        libc::SYS_msgrcv,
        libc::SYS_msgctl,
        libc::SYS_semop,
        libc::SYS_semtimedop,
        libc::SYS_semctl,
        libc::SYS_mq_open,
        libc::SYS_mq_unlink,
        // Signals that name any process or group (`tgkill` of itself is allowed by the program):
        // Landlock holds signals in only from ABI 6.
        libc::SYS_kill,
        libc::SYS_tkill,
        libc::SYS_pidfd_send_signal,
        libc::SYS_rt_sigqueueinfo,
        libc::SYS_rt_tgsigqueueinfo,
        // Another process could be slowed or pinned, all of the user's at once included.
        libc::SYS_setpriority,
        libc::SYS_ioprio_set,
        libc::SYS_sched_setscheduler,
        libc::SYS_sched_setattr,
        libc::SYS_sched_setparam,
        libc::SYS_sched_setaffinity,
        libc::SYS_process_madvise,
        libc::SYS_process_mrelease,
        libc::SYS_kcmp,
        libc::SYS_move_pages,
        libc::SYS_migrate_pages,
        // What happens to files it cannot open.
        libc::SYS_inotify_init1,
        libc::SYS_fanotify_init,
        // Landlock does not see these (a mode, an owner, a time, an attribute).
        libc::SYS_fchmod,
        libc::SYS_fchmodat,
        libc::SYS_fchmodat2,
        libc::SYS_fchown,
        libc::SYS_fchownat,
        libc::SYS_setxattr,
        libc::SYS_lsetxattr,
        libc::SYS_fsetxattr,
        libc::SYS_removexattr,
        libc::SYS_lremovexattr,
        libc::SYS_fremovexattr,
        libc::SYS_utimensat,
        // `setxattrat` and `removexattrat` (kernel 6.13), `file_setattr` (6.17).
        463,
        466,
        469,
    ];
    #[cfg(target_arch = "x86_64")]
    calls.extend([
        libc::SYS_chmod,
        libc::SYS_chown,
        libc::SYS_lchown,
        libc::SYS_utime,
        libc::SYS_utimes,
        libc::SYS_futimesat,
        libc::SYS_inotify_init,
        // A new process (aarch64 has `clone` only).
        libc::SYS_fork,
        libc::SYS_vfork,
    ]);
    calls.into_iter().map(|n| n as u32).collect()
}

fn op(code: u32, jt: usize, jf: usize, k: u32) -> libc::sock_filter {
    libc::sock_filter {
        code: code as u16,
        jt: u8::try_from(jt).expect("a short jump"),
        jf: u8::try_from(jf).expect("a short jump"),
        k,
    }
}

/// A block of the program for one call whose argument decides: `test` is run with that argument
/// loaded, ends in `allow` then `deny`, and each of its jumps counts to one of those two.
fn by_argument(
    nr: libc::c_long,
    argument: u32,
    test: &[libc::sock_filter],
) -> Vec<libc::sock_filter> {
    // Offset of the argument's low half in `struct seccomp_data` (little-endian).
    let offset = 16 + 8 * argument;
    let mut block = vec![
        op(
            libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K,
            0,
            test.len() + 3,
            nr as u32,
        ),
        op(libc::BPF_LD | libc::BPF_W | libc::BPF_ABS, 0, 0, offset),
    ];
    block.extend_from_slice(test);
    block.extend([ret(libc::SECCOMP_RET_ALLOW), ret(EPERM)]);
    block
}

const EPERM: u32 = libc::SECCOMP_RET_ERRNO | libc::EPERM as u32;
/// `fcntl`'s "send my signals there" with a thread or group (not in `libc`).
const F_SETOWN_EX: u32 = 15;

fn ret(action: u32) -> libc::sock_filter {
    op(libc::BPF_RET | libc::BPF_K, 0, 0, action)
}

/// The program: another architecture, x32 and the listed calls are `EPERM`; `clone3` is "not
/// there" (its flags cannot be read here, and the C library then uses `clone`); the calls whose
/// argument decides are allowed only in the harmless form; everything else is allowed. Also
/// answers where the program names the process itself: the child writes its id there, which no
/// one knows before the `fork`.
fn filter() -> (Vec<libc::sock_filter>, usize) {
    use libc::{BPF_ABS, BPF_JEQ, BPF_JGE, BPF_JMP, BPF_JSET, BPF_K, BPF_LD, BPF_W};
    // Offsets in `struct seccomp_data`: the call number and the architecture.
    const NR: u32 = 0;
    const ARCH: u32 = 4;
    const NAMESPACES: libc::c_int = libc::CLONE_NEWUSER
        | libc::CLONE_NEWNS
        | libc::CLONE_NEWNET
        | libc::CLONE_NEWPID
        | libc::CLONE_NEWIPC
        | libc::CLONE_NEWUTS
        | libc::CLONE_NEWCGROUP;
    let load = BPF_LD | BPF_W | BPF_ABS;
    let equal = BPF_JMP | BPF_JEQ | BPF_K;
    let any_bit = BPF_JMP | BPF_JSET | BPF_K;

    let mut program = vec![
        op(load, 0, 0, ARCH),
        op(equal, 1, 0, AUDIT_ARCH),
        ret(EPERM),
        op(load, 0, 0, NR),
        op(BPF_JMP | BPF_JGE | BPF_K, 0, 1, X32_BIT),
        ret(EPERM),
        op(equal, 0, 1, libc::SYS_clone3 as u32),
        ret(libc::SECCOMP_RET_ERRNO | libc::ENOSYS as u32),
    ];
    // `clone`: a thread of this process, and no new namespace. Anything else is a new process,
    // which would outlive the run's deadline and have limits of its own.
    program.extend(by_argument(
        libc::SYS_clone,
        0,
        &[
            op(any_bit, 2, 0, NAMESPACES as u32),
            op(any_bit, 0, 1, libc::CLONE_THREAD as u32),
        ],
    ));
    // Resource limits of itself only: another process could be given one that kills it.
    program.extend(by_argument(libc::SYS_prlimit64, 0, &[op(equal, 0, 1, 0)]));
    // Signals to its own threads only (what `abort` and the C library send).
    let own = program.len() + 2;
    program.extend(by_argument(libc::SYS_tgkill, 0, &[op(equal, 0, 1, 0)]));
    // Nobody else is made the receiver of a descriptor's signals.
    program.extend(by_argument(
        libc::SYS_fcntl,
        1,
        &[
            op(equal, 2, 0, libc::F_SETOWN as u32),
            op(equal, 1, 0, F_SETOWN_EX),
        ],
    ));
    // It goes on dying with Kourier.
    program.extend(by_argument(
        libc::SYS_prctl,
        0,
        &[op(equal, 1, 0, libc::PR_SET_PDEATHSIG as u32)],
    ));
    for nr in deny_list() {
        program.extend([op(equal, 0, 1, nr), ret(EPERM)]);
    }
    program.push(ret(libc::SECCOMP_RET_ALLOW));
    (program, own)
}
