//! The attachments' folder (`dcc_infra::attachment_folder`): how long each
//! file in it stays, and how one another computer's desktop attaches to a
//! task here arrives, of any size up to [`MAX_BYTES`]. Each comes in pieces, by position, into its own folder
//! under `~/.dcc/attachments`: on disk (a Linux server's `/tmp` is its
//! memory, and forgets on a restart), and under its real name only once it
//! is whole and its sum is right. A sender that lost its connection asks
//! where it stopped and goes on.
//!
//! `<id>/<name>`, beside `.part` and `.size` while it comes and `.owners`,
//! the conversations whose prompts name it: written as the message goes, or
//! read from the messages later ([`Uploads::adopt`]). It goes with the last
//! of them ([`Uploads::sweep`]); one no prompt ever named goes after a day.

use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

/// Orca's and T3's limit for a file sent straight to a machine.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// The largest piece a machine takes at once.
pub const PIECE: usize = 8 * 1024 * 1024;
/// Left free on the disk for the tasks' own work.
const RESERVE: u64 = 1024 * 1024 * 1024;
/// A file no message named by then was given up on.
const UNNAMED_FOR: Duration = Duration::from_secs(24 * 60 * 60);

const PART: &str = ".part";
const SIZE: &str = ".size";
const OWNERS: &str = ".owners";
/// In the folder itself: the database its conversations are in.
const DATABASE: &str = ".database";

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    TooLarge,
    NoSpace,
    /// No such upload: given up, or never begun.
    Gone,
    /// What arrived is not what was sent.
    Wrong,
    Failed(String),
}

impl From<std::io::Error> for Refused {
    fn from(error: std::io::Error) -> Self {
        match error.kind() {
            std::io::ErrorKind::NotFound => Self::Gone,
            std::io::ErrorKind::StorageFull => Self::NoSpace,
            _ => Self::Failed(error.to_string()),
        }
    }
}

pub struct Uploads {
    root: PathBuf,
    /// One change at a time: a piece sent again while its first try is
    /// still being written must see what that one left.
    turn: Mutex<()>,
}

/// This computer's, or none without a home folder to keep them in.
pub fn shared() -> Option<&'static Uploads> {
    static SHARED: std::sync::OnceLock<Option<Uploads>> = std::sync::OnceLock::new();
    SHARED
        .get_or_init(|| dcc_infra::attachment_folder::root().map(Uploads::at))
        .as_ref()
}

impl Uploads {
    pub fn at(root: PathBuf) -> Self {
        Self {
            root,
            turn: Mutex::new(()),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ()> {
        self.turn.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// An upload's folder; none for what is not an id of ours.
    fn dir(&self, id: &str) -> Result<PathBuf, Refused> {
        if id.len() != 32 || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(Refused::Gone);
        }
        let dir = self.root.join(id);
        if dir.is_dir() {
            Ok(dir)
        } else {
            Err(Refused::Gone)
        }
    }

    /// Room for a file of `size` bytes: its id.
    pub fn begin(&self, name: &str, size: u64) -> Result<String, Refused> {
        if size > MAX_BYTES {
            return Err(Refused::TooLarge);
        }
        let _turn = self.lock();
        std::fs::create_dir_all(&self.root)?;
        let free = free_bytes(&self.root).unwrap_or(u64::MAX);
        if free < size + self.still_coming() + RESERVE {
            return Err(Refused::NoSpace);
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let dir = self.root.join(&id);
        std::fs::create_dir(&dir)?;
        let name = dcc_infra::prompt_attachments::safe_file_name(name);
        std::fs::write(dir.join(SIZE), format!("{size}\n{name}"))?;
        std::fs::File::create(dir.join(PART))?;
        Ok(id)
    }

    /// What the uploads on their way still take.
    fn still_coming(&self) -> u64 {
        entries(&self.root)
            .filter_map(|dir| {
                let (size, _) = expected(&dir).ok()?;
                let here = dir.join(PART).metadata().ok()?.len();
                Some(size.saturating_sub(here))
            })
            .sum()
    }

    /// Writes a piece where it goes and says how much is here. One that is
    /// already here changes nothing; one from further on waits: the answer
    /// says from where to go on.
    pub fn append(&self, id: &str, offset: u64, bytes: &[u8]) -> Result<u64, Refused> {
        let dir = self.dir(id)?;
        let _turn = self.lock();
        let (size, _) = expected(&dir)?;
        let mut part = std::fs::OpenOptions::new()
            .write(true)
            .open(dir.join(PART))?;
        let here = part.metadata()?.len();
        if offset != here {
            return Ok(here);
        }
        if here + bytes.len() as u64 > size {
            return Err(Refused::Wrong);
        }
        part.seek(SeekFrom::Start(here))?;
        if let Err(error) = part.write_all(bytes) {
            // Half a piece would pass for progress.
            let _ = part.set_len(here);
            return Err(error.into());
        }
        Ok(here + bytes.len() as u64)
    }

    /// The whole file under its name, once its sum is the sender's.
    pub fn finish(&self, id: &str, sum: &str) -> Result<PathBuf, Refused> {
        let dir = self.dir(id)?;
        let _turn = self.lock();
        let (size, name) = expected(&dir)?;
        let part = dir.join(PART);
        // The answer to a first "finish" that got lost on the way.
        if !part.exists() {
            return finished(&dir).ok_or(Refused::Gone);
        }
        if part.metadata()?.len() != size || sum_of(&part)? != sum {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(Refused::Wrong);
        }
        let path = dir.join(true_name(&part, &name)?);
        std::fs::rename(&part, &path)?;
        Ok(path)
    }

    /// The file stays for as long as this conversation does.
    pub fn keep(&self, id: &str, session: &str) -> Result<(), Refused> {
        let dir = self.dir(id)?;
        let _turn = self.lock();
        if finished(&dir).is_none() {
            return Err(Refused::Gone);
        }
        let mut owners = owners(&dir);
        if owners.iter().any(|owner| owner == session) {
            return Ok(());
        }
        owners.push(session.to_string());
        std::fs::write(dir.join(OWNERS), owners.join("\n"))?;
        Ok(())
    }

    /// The sender gave up on it; never one a conversation names.
    pub fn cancel(&self, id: &str) {
        let Ok(dir) = self.dir(id) else { return };
        let _turn = self.lock();
        if owners(&dir).is_empty() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// Whether the files are of the conversations in `database`: a copy of
    /// it, or another app's, knows nothing of them and would let all go. The
    /// first to ask has them, for as long as it exists.
    pub fn of(&self, database: &Path) -> bool {
        let _turn = self.lock();
        let mark = self.root.join(DATABASE);
        let database = std::fs::canonicalize(database).unwrap_or_else(|_| database.into());
        match std::fs::read_to_string(&mark).map(PathBuf::from) {
            Ok(theirs) if theirs != database && theirs.exists() => false,
            Ok(theirs) if theirs == database => true,
            _ => std::fs::write(mark, database.to_string_lossy().as_bytes()).is_ok(),
        }
    }

    /// Whether some file has none of `sessions`: only the messages say then
    /// whether one names it.
    pub fn any_without(&self, sessions: &HashSet<String>) -> bool {
        entries(&self.root).any(|dir| !(owners(&dir).iter()).any(|one| sessions.contains(one)))
    }

    /// Writes down the conversations whose messages name each file, by id.
    pub fn adopt(&self, by: &HashMap<String, Vec<String>>) {
        let _turn = self.lock();
        for (id, sessions) in by {
            let Ok(dir) = self.dir(id) else { continue };
            let mut owners = owners(&dir);
            let known = owners.len();
            for session in sessions {
                if !owners.contains(session) {
                    owners.push(session.clone());
                }
            }
            if owners.len() > known {
                if let Err(error) = std::fs::write(dir.join(OWNERS), owners.join("\n")) {
                    eprintln!("[DCC] an attachment has no conversation written: {error}");
                }
            }
        }
    }

    /// Whether there is anything to sweep.
    pub fn any(&self) -> bool {
        entries(&self.root).next().is_some()
    }

    /// The bytes that go with each task, from the task of each conversation.
    /// A file that conversations of two tasks name goes with neither alone.
    pub fn sizes(&self, tasks: &HashMap<String, String>) -> HashMap<String, u64> {
        let mut sizes = HashMap::new();
        for dir in entries(&self.root) {
            let named: HashSet<&String> = (owners(&dir).iter())
                .filter_map(|owner| tasks.get(owner))
                .collect();
            let file = finished(&dir).and_then(|path| path.metadata().ok());
            if let (Some(file), 1) = (file, named.len()) {
                for task in named {
                    *sizes.entry(task.clone()).or_default() += file.len();
                }
            }
        }
        sizes
    }

    /// Removes what no conversation of `sessions` names any more; never what
    /// something not sent yet does (`waiting`, by id).
    pub fn sweep(&self, sessions: &HashSet<String>, waiting: &HashSet<String>, now: SystemTime) {
        let _turn = self.lock();
        for dir in entries(&self.root) {
            let id = dir.file_name().unwrap_or_default().to_string_lossy();
            if waiting.contains(id.as_ref()) {
                continue;
            }
            let owners = owners(&dir);
            let stays = if owners.is_empty() {
                last_change(&dir)
                    .and_then(|at| now.duration_since(at).ok())
                    .is_none_or(|age| age < UNNAMED_FOR)
            } else {
                owners.iter().any(|owner| sessions.contains(owner))
            };
            if !stays {
                let _ = std::fs::remove_dir_all(dir);
            }
        }
    }
}

fn entries(root: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
}

/// The size and the name the sender said.
fn expected(dir: &Path) -> Result<(u64, String), Refused> {
    let text = std::fs::read_to_string(dir.join(SIZE))?;
    text.split_once('\n')
        .and_then(|(size, name)| Some((size.parse().ok()?, name.to_string())))
        .ok_or(Refused::Gone)
}

/// The whole file, the only one here without a leading dot.
fn finished(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .find(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path())
}

fn owners(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join(OWNERS))
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

fn last_change(dir: &Path) -> Option<SystemTime> {
    let folder = dir.metadata().ok()?.modified().ok();
    let part = dir.join(PART).metadata().ok();
    folder.max(part.and_then(|part| part.modified().ok()))
}

fn sum_of(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut piece = vec![0u8; 1024 * 1024];
    loop {
        let read = file.read(&mut piece)?;
        if read == 0 {
            return Ok(format!("{:x}", hasher.finalize()));
        }
        hasher.update(&piece[..read]);
    }
}

/// An image is named by what it is: the providers attach it by its
/// extension, and a screenshot can carry another's.
fn true_name(part: &Path, name: &str) -> std::io::Result<String> {
    use dcc_infra::prompt_attachments::{image_media_type, sniff_image};
    let mut head = Vec::new();
    std::fs::File::open(part)?.take(16).read_to_end(&mut head)?;
    let named = image_media_type(Path::new(name));
    Ok(match sniff_image(&head) {
        Some((media, extension)) if named != Some(media) => Path::new(name)
            .with_extension(extension)
            .to_string_lossy()
            .to_string(),
        _ => name.to_string(),
    })
}

/// Bytes a normal user may still write on the disk that has `path`.
#[cfg(unix)]
fn free_bytes(path: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: a valid C string and room for the answer.
    if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: `statvfs` answered 0, so it filled the struct.
    let stat = unsafe { stat.assume_init() };
    #[allow(clippy::unnecessary_cast)]
    Some(stat.f_bavail as u64 * stat.f_frsize as u64)
}

#[cfg(not(unix))]
fn free_bytes(_path: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sum(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    fn uploads() -> (tempfile::TempDir, Uploads) {
        let dir = tempfile::tempdir().unwrap();
        let uploads = Uploads::at(dir.path().join("attachments"));
        (dir, uploads)
    }

    #[test]
    fn a_file_comes_in_pieces_and_shows_only_when_whole() {
        let (_dir, uploads) = uploads();
        let id = uploads.begin("Gravação de Tela.mov", 10).unwrap();
        assert_eq!(uploads.append(&id, 0, b"01234"), Ok(5));
        // The same piece again, and one from further on: go on from 5.
        assert_eq!(uploads.append(&id, 0, b"01234"), Ok(5));
        assert_eq!(uploads.append(&id, 8, b"89"), Ok(5));
        assert_eq!(uploads.keep(&id, "s-1"), Err(Refused::Gone));
        assert_eq!(uploads.append(&id, 5, b"56789"), Ok(10));
        let path = uploads.finish(&id, &sum(b"0123456789")).unwrap();
        assert!(path.ends_with(format!("{id}/Gravação-de-Tela.mov")));
        assert_eq!(std::fs::read(&path).unwrap(), b"0123456789");
        // The answer got lost: asked again, the same one.
        assert_eq!(uploads.finish(&id, "x"), Ok(path));
    }

    #[test]
    fn what_is_wrong_too_large_or_not_ours_is_refused() {
        let (_dir, uploads) = uploads();
        assert_eq!(
            uploads.begin("a.mov", MAX_BYTES + 1),
            Err(Refused::TooLarge)
        );
        let id = uploads.begin("a.mov", 3).unwrap();
        assert_eq!(uploads.append(&id, 0, b"1234"), Err(Refused::Wrong));
        uploads.append(&id, 0, b"123").unwrap();
        assert_eq!(uploads.finish(&id, &sum(b"321")), Err(Refused::Wrong));
        assert_eq!(uploads.append(&id, 3, b""), Err(Refused::Gone));
        for id in ["..", "", "../../etc", &"g".repeat(32)] {
            assert_eq!(uploads.append(id, 0, b"1"), Err(Refused::Gone));
        }
    }

    #[test]
    fn an_image_is_named_by_what_it_is() {
        let (_dir, uploads) = uploads();
        let png = b"\x89PNG\r\n\x1a\nphoto";
        for (name, shown) in [("shot.jpg", "shot.png"), ("shot.png", "shot.png")] {
            let id = uploads.begin(name, png.len() as u64).unwrap();
            uploads.append(&id, 0, png).unwrap();
            let path = uploads.finish(&id, &sum(png)).unwrap();
            assert!(path.ends_with(shown), "{path:?}");
        }
    }

    #[test]
    fn a_file_goes_with_the_last_conversation_that_names_it() {
        let (_dir, uploads) = uploads();
        let whole = |name: &str| {
            let id = uploads.begin(name, 1).unwrap();
            uploads.append(&id, 0, b"1").unwrap();
            (uploads.finish(&id, &sum(b"1")).unwrap(), id)
        };
        let (shared, id) = whole("a.mov");
        uploads.keep(&id, "s-1").unwrap();
        uploads.keep(&id, "s-2").unwrap();
        uploads.keep(&id, "s-2").unwrap();
        let (unnamed, _) = whole("b.mov");
        let live = |ids: &[&str]| ids.iter().map(|id| id.to_string()).collect::<HashSet<_>>();
        let now = SystemTime::now();
        // Given up on by the sender, but a conversation names it.
        uploads.cancel(&id);
        let tasks = |of_2: &str| {
            HashMap::from([
                ("s-1".to_string(), "t-1".to_string()),
                ("s-2".to_string(), of_2.to_string()),
            ])
        };
        let sizes = uploads.sizes(&tasks("t-1"));
        assert_eq!(sizes, HashMap::from([("t-1".to_string(), 1)]));
        assert!(uploads.sizes(&tasks("t-2")).is_empty(), "of two tasks");
        let none = HashSet::new();
        uploads.sweep(&live(&["s-2"]), &none, now);
        assert!(shared.exists() && unnamed.exists());
        uploads.sweep(&live(&["s-3"]), &none, now);
        assert!(!shared.exists() && unnamed.exists());
        uploads.sweep(&live(&[]), &none, now + UNNAMED_FOR * 2);
        assert!(!unnamed.exists() && !uploads.any());
    }

    #[test]
    fn a_pasted_image_is_of_the_conversation_its_message_is_in() {
        let (_dir, uploads) = uploads();
        let save = || {
            let id = uuid::Uuid::new_v4();
            dcc_infra::attachment_folder::save_in(&uploads.root, id, "a.png", b"1").unwrap();
            id.simple().to_string()
        };
        let (sent, draft, forgotten) = (save(), save(), save());
        let live = HashSet::from(["s-1".to_string()]);
        let kept = |id: &str| uploads.root.join(id).exists();
        assert!(uploads.any_without(&live));
        uploads.adopt(&HashMap::from([
            (sent.clone(), vec!["s-1".to_string()]),
            // A message may name one that is long gone.
            ("0".repeat(32), vec!["s-1".to_string()]),
        ]));
        let task = HashMap::from([("s-1".to_string(), "t-1".to_string())]);
        assert_eq!(uploads.sizes(&task)["t-1"], 1);
        let waiting = HashSet::from([draft.clone()]);
        let later = SystemTime::now() + UNNAMED_FOR * 2;
        uploads.sweep(&live, &waiting, later);
        assert!(kept(&sent) && kept(&draft) && !kept(&forgotten));
        uploads.sweep(&live, &HashSet::new(), later);
        assert!(kept(&sent) && !kept(&draft));
        assert!(!uploads.any_without(&live));
    }

    #[test]
    fn another_database_never_decides_what_goes() {
        let (dir, uploads) = uploads();
        std::fs::create_dir_all(&uploads.root).unwrap();
        let [mine, copy] = ["mine.sqlite", "copy.sqlite"].map(|name| dir.path().join(name));
        std::fs::write(&mine, b"").unwrap();
        std::fs::write(&copy, b"").unwrap();
        assert!(uploads.of(&mine) && !uploads.of(&copy) && uploads.of(&mine));
        // Its own is gone for good: the next one has them.
        std::fs::remove_file(&mine).unwrap();
        assert!(uploads.of(&copy));
    }
}
