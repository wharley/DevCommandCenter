//! Files a person attaches to a prompt. The composer serializes each one into
//! the prompt as `@/absolute/path` (`apps/desktop/src/lib/prompt-attachments.ts`)
//! and providers with native image input attach the images it references
//! (`dcc-providers` `referenced_image_paths`). Pasted images and the
//! phone's attachments are saved in `attachment_folder`.
use std::path::{Path, PathBuf};
use uuid::Uuid;

use crate::attachment_folder;

/// Largest image a thumbnail is read for (the desktop's composer preview).
pub const IMAGE_PREVIEW_MAX_BYTES: u64 = 15 * 1024 * 1024;

/// Largest audio file the person's message plays inline (voice notes are far
/// smaller; a podcast-sized file just stays a chip).
pub const AUDIO_PREVIEW_MAX_BYTES: u64 = 30 * 1024 * 1024;

/// Largest file the phone may attach, after its own compression.
pub const MAX_PHONE_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;

/// Saves a pasted image as `dcc_img_<uuid>.<extension>` in the attachments'
/// folder (`attachment_folder`).
pub fn save_image(bytes: &[u8], extension: &str) -> std::io::Result<PathBuf> {
    let id = Uuid::new_v4();
    let name = format!("dcc_img_{id}.{extension}");
    match attachment_folder::root() {
        Some(root) => attachment_folder::save_in(&root, id, &name, bytes),
        None => {
            let path = std::env::temp_dir().join(name);
            std::fs::write(&path, bytes)?;
            Ok(path)
        }
    }
}

/// The image as a prompt can reference it: providers read `@/path.png` up
/// to the first space, so one whose path has a space (a CleanShot capture,
/// "Screenshot 2026-11-10 at 12.06.png") is copied to the attachments'
/// folder as `dcc_img_<uuid>`. So is one in the temp folder (a screenshot
/// dragged from its corner preview), which the system empties. Any other
/// path, or a copy that fails, stays as it is.
pub fn image_for_prompt(path: &Path) -> PathBuf {
    let spaced = path.to_string_lossy().chars().any(char::is_whitespace);
    if !spaced && !in_temp(path) {
        return path.to_path_buf();
    }
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("png")
        .to_ascii_lowercase();
    std::fs::read(path)
        .and_then(|bytes| save_image(&bytes, &extension))
        .unwrap_or_else(|_| path.to_path_buf())
}

/// Any other file the same way: one in the temp folder (a voice note dragged
/// out of a chat) is copied, unless it is too large for a message to show.
pub fn file_for_prompt(path: &Path) -> PathBuf {
    let small = std::fs::metadata(path)
        .is_ok_and(|about| about.is_file() && about.len() <= AUDIO_PREVIEW_MAX_BYTES);
    if !small || !in_temp(path) {
        return path.to_path_buf();
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    std::fs::read(path)
        .and_then(|bytes| save_file(&bytes, &name))
        .unwrap_or_else(|_| path.to_path_buf())
}

/// Whether the system may empty the folder `path` is in. The attachments'
/// own folder never counts (a development build keeps it there).
fn in_temp(path: &Path) -> bool {
    if attachment_folder::root().is_some_and(|root| path.starts_with(root)) {
        return false;
    }
    let temp = std::env::temp_dir();
    let real = std::fs::canonicalize(&temp).unwrap_or_else(|_| temp.clone());
    path.starts_with(temp) || path.starts_with(real)
}

/// Saves any other file keeping a readable name, so the agent sees
/// `relatorio.pdf` rather than an opaque id.
pub fn save_file(bytes: &[u8], name: &str) -> std::io::Result<PathBuf> {
    let (id, name) = (Uuid::new_v4(), safe_file_name(name));
    match attachment_folder::root() {
        Some(root) => attachment_folder::save_in(&root, id, &name, bytes),
        None => {
            let dir = std::env::temp_dir().join(format!("dcc_file_{id}"));
            std::fs::create_dir(&dir)?;
            let path = dir.join(name);
            std::fs::write(&path, bytes)?;
            Ok(path)
        }
    }
}

/// Image kind by content, never by the name a client sent.
pub fn sniff_image(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("image/png", "png"))
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some(("image/jpeg", "jpg"))
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(("image/gif", "gif"))
    } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        Some(("image/webp", "webp"))
    } else {
        None
    }
}

/// A name that survives the `@path` serialization: one path segment, no
/// whitespace or markup, and an extension (the desktop's parser needs one).
pub fn safe_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut cleaned: String = base
        .chars()
        // macOS writes "ç" as "c" and a mark of its own, which is no letter.
        .filter(|c| !matches!(c, '\u{300}'..='\u{36f}'))
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '-'
            }
        })
        .collect();
    cleaned = cleaned.trim_matches(['.', '-']).to_string();
    if cleaned.chars().count() > 80 {
        let (stem, ext) = split_extension(&cleaned);
        let stem: String = stem.chars().take(60).collect();
        cleaned = match ext {
            Some(ext) => format!("{stem}.{ext}"),
            None => stem,
        };
    }
    if cleaned.is_empty() {
        cleaned = "arquivo".into();
    }
    if split_extension(&cleaned).1.is_none() {
        cleaned.push_str(".txt");
    }
    cleaned
}

fn split_extension(name: &str) -> (&str, Option<&str>) {
    match name.rsplit_once('.') {
        Some((stem, ext))
            if !stem.is_empty()
                && (1..=12).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            (stem, Some(ext))
        }
        _ => (name, None),
    }
}

pub fn image_media_type(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => Some("image/png"),
        Some("jpg") | Some("jpeg") => Some("image/jpeg"),
        Some("gif") => Some("image/gif"),
        Some("webp") => Some("image/webp"),
        _ => None,
    }
}

pub fn audio_media_type(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("mp3") => Some("audio/mpeg"),
        Some("m4a") | Some("mp4a") => Some("audio/mp4"),
        Some("aac") => Some("audio/aac"),
        Some("wav") => Some("audio/wav"),
        Some("ogg") | Some("oga") | Some("opus") => Some("audio/ogg"),
        Some("flac") => Some("audio/flac"),
        Some("aif") | Some("aiff") => Some("audio/aiff"),
        Some("caf") => Some("audio/x-caf"),
        _ => None,
    }
}

pub fn video_media_type(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("mp4") | Some("m4v") => Some("video/mp4"),
        Some("mov") => Some("video/quicktime"),
        Some("webm") => Some("video/webm"),
        Some("mkv") => Some("video/x-matroska"),
        Some("avi") => Some("video/x-msvideo"),
        _ => None,
    }
}

/// What a message shows in place of the file's name: an image, an audio or
/// a video.
pub fn shown_media_type(path: &Path) -> Option<&'static str> {
    image_media_type(path)
        .or_else(|| audio_media_type(path))
        .or_else(|| video_media_type(path))
}

/// The bytes of an absolute audio path, for the player in the person's
/// message. `None` when it is not audio, too large or gone.
pub fn read_audio_bytes(path: &Path, max_bytes: u64) -> Option<Vec<u8>> {
    if !path.is_absolute() {
        return None;
    }
    audio_media_type(path)?;
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > max_bytes {
        return None;
    }
    std::fs::read(path).ok()
}

/// An absolute image path as a data URL, for the thumbnail in the person's
/// message. `None` when it is not an image, too large or gone.
pub fn read_image_data_url(path: &Path, max_bytes: u64) -> Option<String> {
    image_media_type(path)?;
    read_shown_data_url(path, max_bytes)
}

/// The same of anything a message shows (`shown_media_type`).
pub fn read_shown_data_url(path: &Path, max_bytes: u64) -> Option<String> {
    use base64::Engine as _;
    if !path.is_absolute() {
        return None;
    }
    let media_type = shown_media_type(path)?;
    let metadata = std::fs::metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > max_bytes {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:{media_type};base64,{encoded}"))
}

#[cfg(test)]
mod image_for_prompt_tests {
    use super::*;

    #[test]
    fn an_image_with_a_space_is_copied_without_it() {
        let dir = tempfile::tempdir().unwrap();
        let shot = dir.path().join("CleanShot 2026-11-10 at 12.06.37.png");
        std::fs::write(&shot, b"png").unwrap();
        let copied = image_for_prompt(&shot);
        assert_ne!(copied, shot);
        assert!(!copied.to_string_lossy().contains(' '));
        assert_eq!(std::fs::read(&copied).unwrap(), b"png");
        let _ = std::fs::remove_dir_all(copied.parent().unwrap());
        // One the system would delete is copied too; the person's own is not.
        let dragged = dir.path().join("shot.png");
        std::fs::write(&dragged, b"png").unwrap();
        let copied = image_for_prompt(&dragged);
        assert_ne!(copied, dragged);
        assert_eq!(image_for_prompt(&copied), copied, "already kept");
        let _ = std::fs::remove_dir_all(copied.parent().unwrap());
        let own = Path::new("/Users/eu/shot.png");
        assert_eq!(image_for_prompt(own), own);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_stay_one_segment_with_an_extension() {
        assert_eq!(safe_file_name("Gravac\u{327}a\u{303}o.mov"), "Gravacao.mov");
        assert_eq!(safe_file_name("relatório final.pdf"), "relatório-final.pdf");
        assert_eq!(safe_file_name("../../etc/passwd"), "passwd.txt");
        assert_eq!(safe_file_name("C:\\x\\notes.md"), "notes.md");
        assert_eq!(safe_file_name("<script>.html"), "script-.html");
        assert_eq!(safe_file_name(".env"), "env.txt");
        assert_eq!(safe_file_name(""), "arquivo.txt");
        let long = format!("{}.json", "a".repeat(200));
        let cleaned = safe_file_name(&long);
        assert!(cleaned.ends_with(".json") && cleaned.chars().count() <= 65);
    }

    #[test]
    fn images_are_recognized_by_content() {
        assert_eq!(
            sniff_image(b"\x89PNG\r\n\x1a\nrest"),
            Some(("image/png", "png"))
        );
        assert_eq!(
            sniff_image(&[0xff, 0xd8, 0xff, 0xe0]),
            Some(("image/jpeg", "jpg"))
        );
        assert_eq!(sniff_image(b"%PDF-1.7"), None);
    }

    #[test]
    fn saved_files_are_previewable_only_when_they_are_images() {
        let image = save_image(b"\x89PNG\r\n\x1a\nfixture", "png").unwrap();
        assert!(read_image_data_url(&image, IMAGE_PREVIEW_MAX_BYTES)
            .unwrap()
            .starts_with("data:image/png;base64,"));
        assert!(read_image_data_url(&image, 4).is_none());
        let file = save_file(b"hello", "notas.md").unwrap();
        assert_eq!(file.file_name().unwrap(), "notas.md");
        assert!(read_image_data_url(&file, IMAGE_PREVIEW_MAX_BYTES).is_none());
        std::fs::remove_dir_all(image.parent().unwrap()).unwrap();
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn audio_is_read_only_for_audio_paths_within_the_cap() {
        let voice = save_file(b"OggS-fixture", "WhatsApp Audio.opus").unwrap();
        assert_eq!(
            read_audio_bytes(&voice, AUDIO_PREVIEW_MAX_BYTES).as_deref(),
            Some(&b"OggS-fixture"[..])
        );
        assert!(read_audio_bytes(&voice, 4).is_none());
        assert!(
            read_audio_bytes(Path::new("WhatsApp-Audio.opus"), AUDIO_PREVIEW_MAX_BYTES).is_none()
        );
        let notes = save_file(b"hello", "notas.md").unwrap();
        assert!(read_audio_bytes(&notes, AUDIO_PREVIEW_MAX_BYTES).is_none());
        std::fs::remove_dir_all(voice.parent().unwrap()).unwrap();
        std::fs::remove_dir_all(notes.parent().unwrap()).unwrap();
    }
}
