//! Plain bytes written to a file the user chose (Save as Markdown…): the text is already in the
//! viewmodel, so no store key is involved and no core command carries it.

use std::path::Path;

use kourier_blob::{SaveError, SaveMode};

/// Writes `bytes` as the file `dir/name`, replacing a file of that name (the save dialog asked
/// about replacing already). The writer of the plaintext copies does the work: the file appears
/// under its name only when all of it is on the disk, with no executable bit, and a failure
/// leaves nothing behind. `name` is judged by the writer alone ([`kourier_blob::check_name`]: one
/// path component, at most 255 bytes). Blocking: call it on a worker thread. Returns the length.
pub fn write_text(dir: &Path, name: &str, bytes: &[u8]) -> Result<u64, TextFailure> {
    let mut source = bytes;
    kourier_blob::save_to(dir, name, SaveMode::Replace, &mut source).map_err(|e| match e {
        SaveError::NoSpace => TextFailure::NoSpace,
        SaveError::NotWritable => TextFailure::NotWritable,
        SaveError::NoFolder => TextFailure::NoFolder,
        SaveError::BadName => TextFailure::BadName,
        SaveError::Exists => TextFailure::Exists,
        _ => TextFailure::Other,
    })
}

/// How many ` (n)` names [`write_markdown`] tries before it gives up.
const MARKDOWN_TRIES: u32 = 99;

/// Writes the file of Save as Markdown and answers the name it was written under. A name the dialog
/// answered WITH an extension was asked about replacing by the dialog: it replaces ([`write_text`]).
/// A name with none (the dialog adds none: M4, no `defaultSuffix`, so a platform dialog's question
/// is always about the name that is written) gets `.md` here and never replaces anything: a taken
/// name takes ` (1)`, ` (2)` … before the extension, as the saves of attachments do.
pub fn write_markdown(dir: &Path, name: &str, bytes: &[u8]) -> Result<(u64, String), TextFailure> {
    if Path::new(name).extension().is_some() {
        return write_text(dir, name, bytes).map(|n| (n, name.to_owned()));
    }
    let base = format!("{name}.md");
    let mut tried = base.clone();
    for n in 1..=MARKDOWN_TRIES {
        let mut source = bytes;
        match kourier_blob::save_to(dir, &tried, SaveMode::NoReplace, &mut source) {
            Ok(len) => return Ok((len, tried)),
            Err(SaveError::Exists) => tried = numbered(name, n),
            Err(SaveError::NoSpace) => return Err(TextFailure::NoSpace),
            Err(SaveError::NotWritable) => return Err(TextFailure::NotWritable),
            Err(SaveError::NoFolder) => return Err(TextFailure::NoFolder),
            Err(SaveError::BadName) => return Err(TextFailure::BadName),
            Err(_) => return Err(TextFailure::Other),
        }
    }
    Err(TextFailure::Exists)
}

/// `stem (n).md`, the stem cut (at a character) to keep the whole under the writer's name limit.
fn numbered(stem: &str, n: u32) -> String {
    let tail = format!(" ({n}).md");
    let room = kourier_blob::MAX_NAME_BYTES.saturating_sub(tail.len());
    let mut end = stem.len().min(room);
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{tail}", &stem[..end])
}

/// Why [`write_text`] wrote nothing (log-safe: a class, no path, no name).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFailure {
    /// The file system is full.
    NoSpace,
    /// The folder does not let this user write.
    NotWritable,
    /// The folder is gone.
    NoFolder,
    /// The name is not one path component.
    BadName,
    /// Every name tried was taken.
    Exists,
    /// Anything else.
    Other,
}

impl TextFailure {
    /// The class the window words (`markdownFinished`'s reason).
    pub fn class(self) -> &'static str {
        match self {
            Self::NoSpace => "nospace",
            Self::NotWritable => "notwritable",
            Self::NoFolder => "nofolder",
            Self::BadName | Self::Exists | Self::Other => "other",
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;

    #[test]
    fn write_text() {
        let dir = tempfile::tempdir().expect("a directory");
        let bytes = "line one\nline two, ünï\n".as_bytes();
        let n = super::write_text(dir.path(), "a note.md", bytes).expect("written");
        assert_eq!(n, bytes.len() as u64);
        let path = dir.path().join("a note.md");
        assert_eq!(
            std::fs::read(&path).expect("read"),
            bytes,
            "every byte, none cut"
        );
        let mode = std::fs::metadata(&path)
            .expect("metadata")
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0, "no executable bit");

        // The dialog asked about replacing: a file of the name is replaced.
        super::write_text(dir.path(), "a note.md", b"new\n").expect("replaced");
        assert_eq!(std::fs::read(&path).expect("read"), b"new\n");

        // A failure leaves nothing behind: no such folder, a name that is not one component.
        let gone = dir.path().join("gone");
        assert!(matches!(
            super::write_text(&gone, "x.md", b"x"),
            Err(TextFailure::NoFolder)
        ));
        assert!(matches!(
            super::write_text(dir.path(), "a/b.md", b"x"),
            Err(TextFailure::BadName)
        ));
        let mut names: Vec<_> = std::fs::read_dir(dir.path())
            .expect("list")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(names, ["a note.md"], "nothing else was left in the folder");
    }

    /// M4: a name with no extension gets `.md` and never replaces; a taken name takes ` (n)`; a name
    /// with an extension was asked about replacing by the dialog and replaces.
    #[test]
    fn write_markdown() {
        let dir = tempfile::tempdir().expect("a directory");
        let read = |name: &str| std::fs::read(dir.path().join(name)).expect("read");
        let (n, name) = super::write_markdown(dir.path(), "notes", b"one\n").expect("written");
        assert_eq!((n, name.as_str()), (4, "notes.md"));
        assert_eq!(read("notes.md"), b"one\n");
        // `notes` with `notes.md` present: the next free name, the old file untouched.
        let (_, name) = super::write_markdown(dir.path(), "notes", b"two\n").expect("written");
        assert_eq!(name, "notes (1).md");
        let (_, name) = super::write_markdown(dir.path(), "notes", b"three\n").expect("written");
        assert_eq!(name, "notes (2).md");
        assert_eq!(read("notes.md"), b"one\n", "notes.md keeps its bytes");
        assert_eq!(read("notes (1).md"), b"two\n");
        assert_eq!(read("notes (2).md"), b"three\n");
        // With an extension the dialog asked: replaced, under the same name.
        let (_, name) = super::write_markdown(dir.path(), "notes.md", b"new\n").expect("replaced");
        assert_eq!(name, "notes.md");
        assert_eq!(read("notes.md"), b"new\n");
        // A long stem is cut to the name limit, whole characters only.
        let long = "é".repeat(126);
        super::write_markdown(dir.path(), &long, b"x").expect("written");
        let (_, taken) = super::write_markdown(dir.path(), &long, b"y").expect("written");
        assert!(
            taken.len() <= 255 && taken.ends_with(" (1).md"),
            "{}",
            taken.len()
        );
    }
}
