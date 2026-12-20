//! What lets an agent on a machine understand an attached audio: the
//! transcriber in DCC's Linux engine (`whisper/`, built by
//! `scripts/build-machine-audio.mjs`) with the converter and the model that
//! "Preparar a máquina" downloads (`dcc-server` `machine_audio`). Only a
//! machine DCC installed has the engine, so a desktop never sees any of it.

use std::path::{Path, PathBuf};

/// Where the converter and the model land, with `ready` written last.
pub fn tools_dir(home: &Path) -> PathBuf {
    home.join(".dcc/tools/audio")
}

/// The engine's transcriber, when this machine's engine carries it.
pub fn transcriber(home: &Path) -> Option<PathBuf> {
    let path = home.join(".dcc/runtime/current/whisper/transcribe");
    path.is_file().then_some(path)
}

/// Whether an audio can be transcribed here now.
pub fn ready(home: &Path) -> bool {
    transcriber(home).is_some() && tools_dir(home).join("ready").is_file()
}

/// The line every turn's instructions carry on a machine that is ready. It
/// is there with or without an audio in the message: one may come as
/// guidance, or be asked about turns later.
pub fn instructions(home: &Path) -> Option<String> {
    if !ready(home) {
        return None;
    }
    let command = transcriber(home)?;
    Some(format!(
        "To know what is said in an audio or video file the user attaches, run \
         `{} -l <language, e.g. pt> <file>`: it prints the transcript and needs nothing else \
         installed. A run takes up to about two minutes: give the command a timeout of at least \
         180 seconds and wait for it, never in the background. A long recording comes in parts: \
         while the output ends saying there is more, run the same command again. Names and \
         brands can come out misspelled.",
        command.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_machine_with_the_engine_and_the_download_says_so() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        // A desktop: nothing of it.
        assert!(transcriber(home).is_none() && instructions(home).is_none());
        let engine = home.join(".dcc/runtime/current/whisper");
        std::fs::create_dir_all(&engine).unwrap();
        std::fs::write(engine.join("transcribe"), "").unwrap();
        // The engine alone is not enough.
        assert!(transcriber(home).is_some() && instructions(home).is_none());
        std::fs::create_dir_all(tools_dir(home)).unwrap();
        std::fs::write(tools_dir(home).join("ready"), "").unwrap();
        let line = instructions(home).unwrap();
        assert!(line.contains(".dcc/runtime/current/whisper/transcribe -l"));
    }
}
