//! `cargo xtask dist-engine`: the release build of `kourier-engine` for the VS Code extension's
//! VSIX (X5a), on top of [`super::dist`]: the same build directory, the same path mapping and
//! cleared variables, the same split of the symbol table and the same search for private names.
//!
//! ```text
//! target/dist-engine/
//!   kourier-engine              0755, no symbol table
//!   THIRD-PARTY-NOTICES.html    dist's own notices
//!   LICENSE
//!   BUILD-INFO.json             version, commit, dirty, features, rustc, protocol, sha256, NEEDED, tags
//!   SHA256SUMS                  the four files above (what the packer of kourier-vscode checks)
//!   kourier-engine-<version>-linux-<arch>-names[-dirty].tar.gz   the symbol table (never in the VSIX)
//!   SHA256SUMS.names
//! ```
//!
//! Every check is an error: the libraries the binary needs are a subset of the C and C++ runtime,
//! its highest glibc and libstdc++ tags are within the floor of the AppImage, `--version` prints
//! the version, `--fixture` is refused (the build has no test network) and the shipped file has
//! no symbol table. The two programs the checks start run in `unshare -rn` with a private
//! environment: no network, no real profile.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use super::dist::{
    BUILD_DIR, BUILD_FEATURE_ARGS, Extra, FIXTURE_REFUSAL, VERSION_TIMEOUT, Version, VersionTags,
    Who, all_needles, build_release, find_all, git_state, host_is_project_name, human, minutes,
    parse_dynamic_section, parse_version_tags, print_scan, raise_for_version_references,
    read_commit, run_limited, same_state, scan_bytes, sha256_of, stdout_of, third_party_notices,
    workspace_version, zstd_frames,
};
use super::root;

/// The default output directory, below the workspace.
const DEFAULT_OUT: &str = "target/dist-engine";

/// The binary's name, in the build directory and in the output.
const ENGINE: &str = "kourier-engine";

/// The files of the output that the VSIX carries, and `SHA256SUMS` lists.
pub(crate) const SHIPPED_FILES: [&str; 4] = [
    ENGINE,
    "THIRD-PARTY-NOTICES.html",
    "LICENSE",
    "BUILD-INFO.json",
];

const SUMS: &str = "SHA256SUMS";
const NAMES_SUMS: &str = "SHA256SUMS.names";
const INFO: &str = "BUILD-INFO.json";
const STAGE: &str = ".dist-engine-stage";

/// The file that says an output directory is this tool's own. Some of the names written there
/// (`LICENSE`, `SHA256SUMS`) may be anybody's, so a directory that holds something and has no
/// marker is refused before anything in it is touched.
const MARKER: &str = ".kourier-dist-engine";

/// The stamp beside the binary: what it was built from.
const STAMP_FILE: &str = "kourier-engine.dist-stamp";
const STAMP_HEADER: &str = "kourier-engine-stamp 1";

/// The libraries the engine may need (the name before `.so`): the C and C++ runtime of the
/// system, nothing else (no Qt, no audio, no TLS library of the system).
const ALLOWED_NEEDED: [&str; 4] = ["libc", "libm", "libstdc++", "libgcc_s"];

/// The floor of the AppImage (`ubuntu 24.04`): the highest glibc tag the engine may name.
pub(crate) const GLIBC_MAX: [u32; 2] = [2, 39];
/// And the highest libstdc++ tag (GCC 13.3's).
pub(crate) const GLIBCXX_MAX: [u32; 3] = [3, 4, 33];

const USAGE: &str = "usage: cargo xtask dist-engine [--out <dir>] [--allow-dirty]

  --out <dir>     write the files below <dir> (default: target/dist-engine)
  --allow-dirty   build a working tree with uncommitted changes (BUILD-INFO.json says dirty, the
                  names archive ends in -dirty)
  -h, --help      print this and do nothing else

The output directory is emptied of the files of an earlier run first, also when the run then
refuses an option. A directory that holds something else is refused and not touched.";

/// What `dist-engine` was asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// Where the files go.
    pub out: PathBuf,
    /// Build a tree with changes.
    pub allow_dirty: bool,
}

/// Whether the arguments ask for the usage, wherever on the line.
fn asks_for_help(args: &[String]) -> bool {
    args.iter().any(|a| a == "--help" || a == "-h")
}

fn out_of(dir: &str, cwd: &Path) -> Result<PathBuf> {
    if dir.is_empty() {
        bail!("--out needs a directory\n{USAGE}");
    }
    Ok(std::path::absolute(cwd.join(dir))?)
}

/// The output directory the arguments name (the last `--out`), found without judging anything
/// else: the directory is emptied before the options are checked.
pub fn out_dir_of(args: &[String], cwd: &Path) -> Result<PathBuf> {
    let mut out = root().join(DEFAULT_OUT);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if arg == "--out" {
            out = out_of(it.next().context("--out needs a directory")?, cwd)?;
        } else if let Some(dir) = arg.strip_prefix("--out=") {
            out = out_of(dir, cwd)?;
        }
    }
    Ok(out)
}

/// Parses the arguments; a relative `--out` is relative to `cwd`.
pub fn parse_options(args: &[String], cwd: &Path) -> Result<Options> {
    let mut opts = Options {
        out: root().join(DEFAULT_OUT),
        allow_dirty: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--allow-dirty" => opts.allow_dirty = true,
            "--out" => {
                opts.out = out_of(it.next().context("--out needs a directory")?, cwd)?;
            }
            other => match other.strip_prefix("--out=") {
                Some(dir) => opts.out = out_of(dir, cwd)?,
                None => bail!("unknown argument {other:?}\n{USAGE}"),
            },
        }
    }
    Ok(opts)
}

/// Whether `name` is a file this tool writes into its output directory.
pub fn is_output(name: &str) -> bool {
    SHIPPED_FILES.contains(&name)
        || name == SUMS
        || name == NAMES_SUMS
        || (name.starts_with("kourier-engine-") && name.ends_with("-names.tar.gz"))
        || (name.starts_with("kourier-engine-") && name.ends_with("-names-dirty.tar.gz"))
        || name == STAGE
}

/// Removes from `out` what an earlier run left and nothing else, and refuses a directory that
/// holds something but is not this tool's ([`MARKER`]). Returns the names removed.
pub fn clear_outputs(out: &Path) -> Result<Vec<String>> {
    let entries = match std::fs::read_dir(out) {
        Ok(entries) => entries.collect::<std::io::Result<Vec<_>>>(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => Err(e),
    }
    .with_context(|| format!("read {}", out.display()))?;
    if !entries.is_empty() && !out.join(MARKER).is_file() {
        bail!(
            "{} holds files and is no output directory of dist-engine (no {MARKER}); nothing was touched, name an empty or a new directory",
            out.display()
        );
    }
    let mut removed = Vec::new();
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_output(&name) {
            continue;
        }
        let path = entry.path();
        let kind = std::fs::symlink_metadata(&path)?.file_type();
        if kind.is_dir() {
            if name == STAGE {
                std::fs::remove_dir_all(&path)?;
                removed.push(format!("{name}/"));
            }
        } else {
            std::fs::remove_file(&path).with_context(|| format!("remove {}", path.display()))?;
            removed.push(name);
        }
    }
    removed.sort();
    Ok(removed)
}

// ---------------------------------------------------------------------------------------
// What judges

/// The libraries in `needed` (sonames from `objdump -p`) that are not the C and C++ runtime.
pub fn needed_problems(needed: &[String]) -> Vec<String> {
    needed
        .iter()
        .filter(|soname| {
            let base = soname.split(".so").next().unwrap_or(soname);
            !(ALLOWED_NEEDED.contains(&base) || base.starts_with("ld-linux"))
        })
        .map(|soname| format!("the engine needs {soname}, which is not in the C and C++ runtime"))
        .collect()
}

/// The tags above the floor.
pub fn tag_problems(tags: &VersionTags) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(v) = &tags.glibc
        && *v > Version(GLIBC_MAX.to_vec())
    {
        out.push(format!(
            "the engine needs glibc {v}; the floor is {}",
            Version(GLIBC_MAX.to_vec())
        ));
    }
    if let Some(v) = &tags.glibcxx
        && *v > Version(GLIBCXX_MAX.to_vec())
    {
        out.push(format!(
            "the engine needs libstdc++ GLIBCXX_{v}; the floor is GLIBCXX_{}",
            Version(GLIBCXX_MAX.to_vec())
        ));
    }
    out
}

/// What `BUILD-INFO.json` says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildInfo {
    pub version: String,
    pub commit: String,
    pub dirty: bool,
    pub features: String,
    pub rustc: String,
    pub protocol: u32,
    pub sha256: String,
    pub needed: Vec<String>,
    pub glibc: Option<String>,
    pub glibcxx: Option<String>,
}

impl BuildInfo {
    /// The text of the file: sorted keys, one trailing newline.
    pub fn render(&self) -> String {
        let value = serde_json::json!({
            "commit": self.commit,
            "dirty": self.dirty,
            "features": self.features,
            "glibc": self.glibc,
            "glibcxx": self.glibcxx,
            "needed": self.needed,
            "protocol": self.protocol,
            "rustc": self.rustc,
            "sha256": self.sha256,
            "version": self.version,
        });
        let mut text = serde_json::to_string_pretty(&value).unwrap_or_default();
        text.push('\n');
        text
    }
}

/// The wire protocol number: `pub const PROTOCOL: u32 = N;` in `crates/kourier-wire/src/lib.rs`.
pub fn protocol_of(lib_rs: &str) -> Result<u32> {
    lib_rs
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("pub const PROTOCOL: u32 =")
                .map(|v| v.trim().trim_end_matches(';').trim())
        })
        .and_then(|v| v.parse().ok())
        .context("crates/kourier-wire/src/lib.rs states no `pub const PROTOCOL: u32 = N;`")
}

/// The names archive of a run.
pub fn names_archive_name(version: &str, arch: &str, dirty: bool) -> String {
    format!(
        "kourier-engine-{version}-linux-{arch}-names{}.tar.gz",
        if dirty { "-dirty" } else { "" }
    )
}

// ---------------------------------------------------------------------------------------
// The stamp

fn render_stamp(commit: &str, dirty: bool, features: &str, rustc: &str, sha: &str) -> String {
    format!(
        "{STAMP_HEADER}\ncommit={commit}\ndirty={dirty}\nfeatures={features}\nrustc={rustc}\nbinary-sha256={sha}\n"
    )
}

fn check_stamp(text: &str, commit: &str, dirty: bool, features: &str, sha: &str) -> Result<()> {
    let mut lines = text.lines();
    if lines.next() != Some(STAMP_HEADER) {
        bail!("the stamp does not start with {STAMP_HEADER:?}");
    }
    let get = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(&format!("{key}=")))
            .map(str::to_owned)
    };
    let want = [
        ("commit", commit.to_owned()),
        ("dirty", dirty.to_string()),
        ("features", features.to_owned()),
        ("binary-sha256", sha.to_owned()),
    ];
    for (key, value) in want {
        if get(key).as_deref() != Some(value.as_str()) {
            bail!("the stamp's {key} is not {value:?}: another build made the binary");
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// Starting the engine for the checks

/// `unshare -rn <binary> <args>` with an empty environment and every directory private to
/// `work`: no network, no real profile, no display.
fn isolated(binary: &Path, work: &Path, args: &[&str]) -> Result<std::process::Output> {
    let home = work.join("home");
    let runtime = work.join("run");
    for dir in [&home, &runtime] {
        std::fs::create_dir_all(dir)?;
        std::fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))?;
    }
    let mut cmd = Command::new("unshare");
    cmd.args(["-rn"])
        .arg(binary)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_RUNTIME_DIR", &runtime);
    run_limited(cmd, VERSION_TIMEOUT).with_context(|| {
        format!(
            "run {} {} in unshare -rn (is `unshare` installed?)",
            binary.display(),
            args.join(" ")
        )
    })
}

/// `--version` prints `kourier-engine <version>`.
fn check_version(binary: &Path, version: &str, work: &Path) -> Result<()> {
    let out = isolated(binary, work, &["--version"])?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        bail!(
            "{} --version exited with {}: {}",
            binary.display(),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    let want = format!("{ENGINE} {version}\n");
    if stdout != want {
        bail!("--version printed {stdout:?}, expected {want:?}");
    }
    Ok(())
}

/// `--fixture` is refused with the words of a build without the test network. The socket is a
/// private one: the engine binds it before it looks at the launch.
fn check_fixture_refused(binary: &Path, work: &Path) -> Result<()> {
    let sock = work.join("run").join("refusal.sock");
    let sock = sock.to_string_lossy().into_owned();
    let out = isolated(binary, work, &["--fixture", "--socket", &sock])?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.status.success() || !stderr.contains(FIXTURE_REFUSAL) {
        bail!(
            "{} --fixture must be refused with \"{FIXTURE_REFUSAL}\" (the build has no test network); it exited with {} and said {:?}",
            binary.display(),
            out.status,
            stderr.trim()
        );
    }
    Ok(())
}

fn has_symbol_table(file: &Path) -> Result<bool> {
    let sections = stdout_of(Command::new("readelf").arg("-SW").arg(file), "readelf -SW")?;
    Ok(crate::names::section_names(&sections)
        .iter()
        .any(|s| s == ".symtab"))
}

// ---------------------------------------------------------------------------------------
// The command

/// `cargo xtask dist-engine`.
pub fn dist_engine(args: &[String]) -> Result<()> {
    let started = Instant::now();
    if asks_for_help(args) {
        println!("{USAGE}");
        return Ok(());
    }
    let cwd = std::env::current_dir()?;
    let out = out_dir_of(args, &cwd)?;
    let removed = clear_outputs(&out)?;
    if !removed.is_empty() {
        eprintln!(
            "dist-engine: removed what an earlier run left in {}: {}",
            out.display(),
            removed.join(", ")
        );
    }
    let opts = parse_options(args, &cwd)?;
    let who = Who::current()?;
    let extra = Extra::current();
    let commit = read_commit()?;
    let dirty = !commit.changes.is_empty();
    if dirty && !opts.allow_dirty {
        let shown: Vec<&str> = commit.changes.iter().take(8).map(String::as_str).collect();
        bail!(
            "the working tree has {} changes (git status --porcelain); commit them, or give --allow-dirty for a build that is only to look at:\n  {}",
            commit.changes.len(),
            shown.join("\n  ")
        );
    }
    let version = workspace_version(&std::fs::read_to_string(root().join("Cargo.toml"))?)?;
    let protocol = protocol_of(&std::fs::read_to_string(
        root().join("crates/kourier-wire/src/lib.rs"),
    )?)?;
    std::fs::create_dir_all(&out).with_context(|| format!("create {}", out.display()))?;
    std::fs::write(
        out.join(MARKER),
        "The files in this directory are cargo xtask dist-engine's; it removes them at its next start.\n",
    )?;
    eprintln!(
        "dist-engine: kourier-engine {version} from commit {} ({}){}",
        &commit.hash[..12],
        commit.date,
        if dirty {
            ", WORKING TREE WITH CHANGES"
        } else {
            ""
        }
    );

    // The build.
    let build_started = Instant::now();
    let build = root().join(BUILD_DIR);
    let binary_path = build.join("release").join(ENGINE);
    let stamp_file = build.join("release").join(STAMP_FILE);
    match std::fs::remove_file(&stamp_file) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("remove {}", stamp_file.display())),
    }
    let features = BUILD_FEATURE_ARGS.join(" ");
    let rustc = stdout_of(Command::new("rustc").arg("-V"), "rustc -V")?
        .trim()
        .to_owned();
    build_release(&who, ENGINE, &BUILD_FEATURE_ARGS)?;
    let (hash, changes) = git_state()?;
    same_state(&commit, &hash, &changes)?;
    let sha = sha256_of(&binary_path)?;
    std::fs::write(
        &stamp_file,
        render_stamp(&commit.hash, dirty, &features, &rustc, &sha),
    )?;
    let build_time = build_started.elapsed();

    // The bytes read once are the ones stamped, scanned and split.
    let stage = out.join(STAGE);
    let _ = std::fs::remove_dir_all(&stage);
    let split_dir = stage.join("split");
    std::fs::create_dir_all(&split_dir)?;
    let built_copy = split_dir.join("built");
    let binary =
        std::fs::read(&binary_path).with_context(|| format!("read {}", binary_path.display()))?;
    std::fs::write(&built_copy, &binary)?;
    let result = (|| -> Result<()> {
        check_stamp(
            &std::fs::read_to_string(&stamp_file)?,
            &commit.hash,
            dirty,
            &features,
            &sha256_of(&built_copy)?,
        )?;
        let needles = all_needles(&who, &extra);
        if extra.host.as_deref().is_some_and(host_is_project_name) {
            eprintln!(
                "dist-engine: the host name equals the project's own name and is not searched"
            );
        }
        eprintln!(
            "dist-engine: searched for: {}",
            needles
                .iter()
                .map(|n| n.label)
                .collect::<Vec<_>>()
                .join(", ")
        );
        let scan = scan_bytes(&binary, &needles, 8);
        print_scan(
            &format!("{} ({})", binary_path.display(), human(binary.len() as u64)),
            &scan,
        );
        let mut private_total = scan.total();
        if let Some((frames, text)) = zstd_frames(&binary)? {
            let inner = scan_bytes(&text, &needles, 8);
            print_scan(&format!("the {frames} zstd frames, decompressed"), &inner);
            private_total += inner.total();
        }
        if private_total > 0 {
            bail!(
                "the binary still holds {private_total} private names (above); find what put them there"
            );
        }
        let split = crate::names::split(&built_copy, &split_dir)?;
        eprintln!(
            "dist-engine: the symbol table is split off: shipped {} ({} bytes), names file {} ({} bytes), build-id {}",
            human(split.shipped_bytes),
            split.shipped_bytes,
            human(split.names_bytes),
            split.names_bytes,
            split.build_id
        );
        let shipped = std::fs::read(&split.shipped)?;
        if !find_all(&shipped, b"crates/kourier-fake/").is_empty() {
            bail!("the binary holds code of crates/kourier-fake: the test network is built in");
        }
        if find_all(&shipped, b"crates/kourier-signal/").is_empty() {
            bail!(
                "the binary holds no code of crates/kourier-signal: the Signal backend is not built in"
            );
        }
        if has_symbol_table(&split.shipped)? {
            bail!("the shipped engine still has a symbol table");
        }

        // The libraries and the tags.
        let dynamic = stdout_of(
            Command::new("objdump").arg("-p").arg(&split.shipped),
            "objdump -p",
        )?;
        let symbols = stdout_of(
            Command::new("objdump").arg("-T").arg(&split.shipped),
            "objdump -T",
        )?;
        let (needed, _) = parse_dynamic_section(&dynamic);
        let mut tags = parse_version_tags(&symbols);
        raise_for_version_references(&mut tags, &dynamic);
        let mut problems = needed_problems(&needed);
        problems.extend(tag_problems(&tags));
        if !problems.is_empty() {
            bail!("{}", problems.join("\n"));
        }
        eprintln!(
            "dist-engine: NEEDED {}; glibc {}, libstdc++ {}",
            needed.join(", "),
            tags.glibc
                .as_ref()
                .map_or("none".into(), ToString::to_string),
            tags.glibcxx
                .as_ref()
                .map_or("none".into(), ToString::to_string)
        );

        // The files.
        let engine_out = out.join(ENGINE);
        std::fs::copy(&split.shipped, &engine_out)?;
        std::fs::set_permissions(
            &engine_out,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )?;
        third_party_notices(&out.join("THIRD-PARTY-NOTICES.html"))?;
        std::fs::copy(root().join("LICENSE"), out.join("LICENSE"))?;
        let info = BuildInfo {
            version: version.clone(),
            commit: commit.hash.clone(),
            dirty,
            features: features.clone(),
            rustc: rustc.clone(),
            protocol,
            sha256: sha256_of(&engine_out)?,
            needed: needed.clone(),
            glibc: tags.glibc.as_ref().map(ToString::to_string),
            glibcxx: tags.glibcxx.as_ref().map(ToString::to_string),
        };
        std::fs::write(out.join(INFO), info.render())?;
        for file in &SHIPPED_FILES[1..] {
            if !out.join(file).is_file() {
                bail!("{file} was not written");
            }
        }

        // The two runs, on the file that is shipped.
        let work = stage.join("run");
        check_version(&engine_out, &version, &work)?;
        check_fixture_refused(&engine_out, &work)?;
        eprintln!(
            "dist-engine: --version prints \"{ENGINE} {version}\" and --fixture is refused (both in unshare -rn)"
        );

        // The names archive, outside of the shipped files.
        let names_stage = stage.join("names").join("kourier-engine-names");
        std::fs::create_dir_all(&names_stage)?;
        std::fs::copy(
            &split.names,
            names_stage.join(split.names.file_name().unwrap_or_default()),
        )?;
        super::dist::pack_tree(
            &stage.join("names"),
            "kourier-engine-names",
            commit.time,
            &out.join(names_archive_name(&version, std::env::consts::ARCH, dirty)),
        )?;
        std::fs::write(
            out.join(SUMS),
            super::dist::checksums(&out, &SHIPPED_FILES)?,
        )?;
        let archive = names_archive_name(&version, std::env::consts::ARCH, dirty);
        std::fs::write(
            out.join(NAMES_SUMS),
            super::dist::checksums(&out, &[archive.as_str()])?,
        )?;
        for sums in [SUMS, NAMES_SUMS] {
            let ok = Command::new("sha256sum")
                .current_dir(&out)
                .args(["--check", "--strict", "--quiet", sums])
                .status()
                .context("run sha256sum --check")?;
            if !ok.success() {
                bail!("sha256sum --check {sums} failed");
            }
        }
        // The engine itself is scanned once more, as it lies in the output.
        for file in SHIPPED_FILES {
            let scan = scan_bytes(&std::fs::read(out.join(file))?, &needles, 5);
            if scan.total() > 0 {
                print_scan(file, &scan);
                bail!("{file} holds private names");
            }
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&stage);
    if let Err(e) = result {
        for name in std::fs::read_dir(&out)?.flatten() {
            let name = name.file_name().to_string_lossy().into_owned();
            if is_output(&name) {
                let _ = std::fs::remove_file(out.join(name));
            }
        }
        return Err(e.context("the checks of the engine failed; the files were removed"));
    }
    eprintln!("dist-engine: files in {}:", out.display());
    eprint!("{}", std::fs::read_to_string(out.join(SUMS))?);
    eprint!("{}", std::fs::read_to_string(out.join(NAMES_SUMS))?);
    eprintln!(
        "dist-engine: time: build {}, in all {}{}",
        minutes(build_time),
        minutes(started.elapsed()),
        if dirty {
            " (NOT a clean build: dirty)"
        } else {
            ""
        }
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory below `TMPDIR` of this test, removed at its end.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(what: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("kourier-dist-engine-{what}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("scratch directory");
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn s(list: &[&str]) -> Vec<String> {
        list.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn the_runtime_libraries_are_the_only_ones_allowed() {
        let ok = s(&[
            "libgcc_s.so.1",
            "libm.so.6",
            "libstdc++.so.6",
            "libc.so.6",
            "ld-linux-x86-64.so.2",
        ]);
        assert!(needed_problems(&ok).is_empty());
        let bad = s(&[
            "libc.so.6",
            "libQt6Core.so.6",
            "libssl.so.3",
            "libdbus-1.so.3",
        ]);
        let problems = needed_problems(&bad);
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems[0].contains("libQt6Core.so.6"));
        // A name that only starts like an allowed one is not it.
        assert_eq!(needed_problems(&s(&["libcrypto.so.3"])).len(), 1);
        assert_eq!(needed_problems(&s(&["libmd.so.0"])).len(), 1);
    }

    fn tags(glibc: &str, glibcxx: &str) -> VersionTags {
        VersionTags {
            glibc: Version::parse(glibc),
            glibcxx: Version::parse(glibcxx),
            ..VersionTags::default()
        }
    }

    #[test]
    fn the_tags_must_stay_within_the_floor_of_the_appimage() {
        assert!(tag_problems(&tags("2.39", "3.4.33")).is_empty());
        assert!(tag_problems(&tags("2.34", "3.4.30")).is_empty());
        assert!(tag_problems(&VersionTags::default()).is_empty());
        let glibc = tag_problems(&tags("2.40", "3.4.33"));
        assert_eq!(glibc.len(), 1);
        assert!(glibc[0].contains("glibc 2.40"), "{glibc:?}");
        let cxx = tag_problems(&tags("2.39", "3.4.34"));
        assert_eq!(cxx.len(), 1);
        assert!(cxx[0].contains("GLIBCXX_3.4.34"), "{cxx:?}");
        assert_eq!(tag_problems(&tags("2.41", "3.5.0")).len(), 2);
    }

    #[test]
    fn the_build_info_names_what_the_packer_reads() {
        let info = BuildInfo {
            version: "0.1.0".into(),
            commit: "a".repeat(40),
            dirty: false,
            features: "--no-default-features --features signal,whatsapp,threema".into(),
            rustc: "rustc 1.99.0".into(),
            protocol: 2,
            sha256: "b".repeat(64),
            needed: s(&["libc.so.6"]),
            glibc: Some("2.38".into()),
            glibcxx: None,
        };
        let text = info.render();
        assert!(text.ends_with("}\n"));
        let v: serde_json::Value = serde_json::from_str(&text).expect("json");
        assert_eq!(v["protocol"], 2);
        assert_eq!(v["dirty"], false);
        assert_eq!(v["sha256"], "b".repeat(64));
        assert_eq!(v["needed"][0], "libc.so.6");
        assert_eq!(v["glibc"], "2.38");
        assert!(v["glibcxx"].is_null());
        assert_eq!(v["version"], "0.1.0");
        assert_eq!(text, info.render(), "the text is the same every time");
    }

    #[test]
    fn the_protocol_is_read_from_the_constant() {
        let lib = "/// the wire\npub const PROTOCOL: u32 = 2;\npub const X: u32 = 9;\n";
        assert_eq!(protocol_of(lib).expect("protocol"), 2);
        assert!(protocol_of("pub const OTHER: u32 = 2;").is_err());
    }

    #[test]
    fn options_and_help() {
        let cwd = Path::new("/somewhere");
        assert!(asks_for_help(&s(&["--allow-dirty", "-h"])));
        assert!(!asks_for_help(&s(&["--allow-dirty"])));
        let o = parse_options(&s(&["--allow-dirty", "--out", "x"]), cwd).expect("ok");
        assert!(o.allow_dirty);
        assert_eq!(o.out, Path::new("/somewhere/x"));
        let err = parse_options(&s(&["--bogus"]), cwd)
            .expect_err("bad")
            .to_string();
        assert!(err.contains("unknown argument \"--bogus\""), "{err}");
        assert!(parse_options(&s(&["--out"]), cwd).is_err());
        assert!(parse_options(&s(&["--out", ""]), cwd).is_err());
        assert_eq!(
            out_dir_of(&s(&["--out=a", "--out", "b"]), cwd).expect("dir"),
            Path::new("/somewhere/b")
        );
    }

    #[test]
    fn only_the_files_of_a_run_are_cleared() {
        let dir = Scratch::new("cleared");
        for name in [
            "kourier-engine",
            "LICENSE",
            "SHA256SUMS",
            "kourier-engine-0.1.0-linux-x86_64-names.tar.gz",
            "mine.txt",
            "kourier-0.1.0-linux-x86_64-unreleased.tar.gz",
        ] {
            std::fs::write(dir.path().join(name), "x").expect("write");
        }
        std::fs::write(dir.path().join(MARKER), "").expect("marker");
        std::fs::create_dir(dir.path().join(STAGE)).expect("dir");
        let removed = clear_outputs(dir.path()).expect("clear");
        assert_eq!(removed.len(), 5, "{removed:?}");
        assert!(dir.path().join("mine.txt").exists());
        assert!(dir.path().join(MARKER).exists());
        assert!(
            dir.path()
                .join("kourier-0.1.0-linux-x86_64-unreleased.tar.gz")
                .exists()
        );
        assert!(
            clear_outputs(&dir.path().join("none"))
                .expect("missing")
                .is_empty()
        );
    }

    /// `--out .` in a checkout must not cost it its LICENSE.
    #[test]
    fn a_directory_of_somebody_else_is_refused_untouched() {
        let dir = Scratch::new("foreign");
        assert!(clear_outputs(dir.path()).expect("empty is fine").is_empty());
        for name in ["LICENSE", "SHA256SUMS", "kourier-engine"] {
            std::fs::write(dir.path().join(name), "theirs").expect("write");
        }
        let err = clear_outputs(dir.path()).expect_err("refused").to_string();
        assert!(err.contains("nothing was touched"), "{err}");
        for name in ["LICENSE", "SHA256SUMS", "kourier-engine"] {
            let text = std::fs::read_to_string(dir.path().join(name)).expect(name);
            assert_eq!(text, "theirs");
        }
        std::fs::write(dir.path().join(MARKER), "").expect("marker");
        assert_eq!(clear_outputs(dir.path()).expect("ours").len(), 3);
    }

    #[test]
    fn the_stamp_ties_the_binary_to_its_commit() {
        let text = render_stamp("abc", false, "f", "rustc 1", "sha");
        assert!(check_stamp(&text, "abc", false, "f", "sha").is_ok());
        assert!(check_stamp(&text, "abd", false, "f", "sha").is_err());
        assert!(check_stamp(&text, "abc", true, "f", "sha").is_err());
        assert!(check_stamp(&text, "abc", false, "g", "sha").is_err());
        assert!(check_stamp(&text, "abc", false, "f", "other").is_err());
        assert!(check_stamp("nope", "abc", false, "f", "sha").is_err());
    }

    #[test]
    fn the_names_archive_has_a_name_that_says_dirty() {
        assert_eq!(
            names_archive_name("0.1.0", "x86_64", true),
            "kourier-engine-0.1.0-linux-x86_64-names-dirty.tar.gz"
        );
    }
}
