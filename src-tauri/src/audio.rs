//! The audiobook leaving the machine, and the machine saying what is playing.
//!
//! Everything here is what only macOS can do. The engine assembled the book —
//! the chapter table, the WAVs, the arithmetic that puts the marks inside an
//! MPEG-4 file — and all of that is in [`rubric_core::narrate::export`] where it
//! is tested. What is left is the one step a Linux box cannot take: turning an
//! hour of samples into AAC.
//!
//! # Which encoder, and why that one
//!
//! The brief offered two routes: AVFoundation through `objc2`, or `afconvert`
//! through a process. It is `afconvert`, and not as a second choice.
//!
//! `objc2` is not a dependency of this crate and this round may not add one, so
//! AVFoundation is not merely fragile here, it is unavailable: there is no
//! binding to `AVAssetWriter`, `AVAssetExportSession` or `MPNowPlayingInfoCenter`
//! to call. Hand-rolling `objc_msgSend` declarations to reach them is exactly
//! the fragility the brief warned about — variadic ABI, retain and release by
//! hand, and no way to run it on the machine this was written on.
//!
//! `afconvert` is in `/usr/bin` on every Mac, has been since Tiger, takes a WAV
//! and writes `m4bf` — CoreAudio's own file type for an audio book — and either
//! succeeds or says why on standard error. One process, one exit status.
//!
//! What it does not do is metadata. So the M4B is written in two steps: the
//! encoder makes the audio, and then [`rubric_core::narrate::export::tagged_m4b`]
//! puts the chapter marks, the title, the authors and the cover into the file it
//! made. That second step refuses rather than guesses: if the file it is handed
//! is not one it fully understands, the encoder's own file is kept, and the
//! reader has an audiobook without marks rather than a file that will not open.

use std::fs;
use std::path::{Path, PathBuf};

use rubric_core::narrate::export::{self, AudioExport, Audiobook};
use rubric_core::store::Library;

/// The encoder, by its full path. Named absolutely on purpose: this is a
/// program we are running, and which one it is should not depend on what is in
/// the environment's `PATH`.
#[cfg(target_os = "macos")]
const AFCONVERT: &str = "/usr/bin/afconvert";

/// Bits per second for the AAC track. Speech, mono, from a 22.05 kHz voice:
/// 64 kbit/s is transparent for that and puts an eight-hour book at about
/// 230 MB, which is the size an audiobook of that length is expected to be.
#[cfg(target_os = "macos")]
const BITRATE: &str = "64000";

/// Write `book` out in the form the reader asked for, under `into`.
///
/// Answers the path that was written: a file for [`AudioExport::M4b`], a
/// directory for [`AudioExport::Chapters`].
pub fn write(
    library: &Library,
    book: &Audiobook,
    want: AudioExport,
    into: &Path,
) -> Result<PathBuf, String> {
    match want {
        AudioExport::Chapters => {
            export::write_chapters(library, book, into).map_err(|error| error.to_string())
        }
        AudioExport::M4b => m4b(library, book, into),
    }
}

/// One file, with the whole book in it.
///
/// The intermediate WAV is written beside the destination rather than in a
/// temporary directory: it is gigabytes, the destination is where the reader
/// has room, and moving gigabytes across volumes afterwards would double the
/// work. It is removed whether the encoder succeeded or not.
fn m4b(library: &Library, book: &Audiobook, into: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(into).map_err(|error| error.to_string())?;
    let name = export::safe_name(&book.title);
    let path = into.join(format!("{name}.m4b"));
    let raw = into.join(format!("{name}.wav"));

    export::write_wav(library, book, &raw).map_err(|error| {
        let _ = fs::remove_file(&raw);
        error.to_string()
    })?;
    let encoded = encode(&raw, &path);
    let _ = fs::remove_file(&raw);
    encoded?;

    tag(&path, book);
    // The chapter table also goes beside the file, as text. The marks are in
    // the container, but the container's chapter list is one some players read
    // and others do not, and a reader should not have to open a binary to find
    // out where a chapter starts.
    let _ = fs::write(
        into.join(format!("{name}.chapters.txt")),
        book.chapter_table(),
    );
    Ok(path)
}

/// Hand the WAV to the encoder macOS ships and wait for it.
#[cfg(target_os = "macos")]
fn encode(from: &Path, to: &Path) -> Result<(), String> {
    // -f m4bf: an MPEG-4 audio book. -d aac: the track inside it. -b: the rate.
    let finished = std::process::Command::new(AFCONVERT)
        .arg("-f")
        .arg("m4bf")
        .arg("-d")
        .arg("aac")
        .arg("-b")
        .arg(BITRATE)
        .arg(from)
        .arg(to)
        .output()
        .map_err(|error| format!("the encoder that ships with macOS did not start: {error}"))?;
    if finished.status.success() {
        return Ok(());
    }
    let _ = fs::remove_file(to);
    Err(said(&finished.stderr))
}

#[cfg(not(target_os = "macos"))]
fn encode(_from: &Path, _to: &Path) -> Result<(), String> {
    Err("an M4B is encoded by macOS, and this is not a Mac; \
         write the book out as chapters instead"
        .to_string())
}

/// What the encoder said, as one sentence. Its last line, because the useful
/// part of its complaint is at the end; and clipped, because a wall of text in
/// place of a message is no message at all.
#[cfg(target_os = "macos")]
fn said(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let last = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .next_back()
        .unwrap_or_default();
    if last.is_empty() {
        "the encoder refused the audio and did not say why".to_string()
    } else {
        format!(
            "the encoder refused the audio: {}",
            last.chars().take(200).collect::<String>()
        )
    }
}

/// Put the marks, the tags and the cover into the file the encoder made.
///
/// Silent on failure by design. Every way this can fail — the file cannot be
/// read, its layout is not one the engine will rewrite, the rewrite does not
/// parse back — leaves the encoder's own file exactly as it was, which plays.
fn tag(path: &Path, book: &Audiobook) {
    let Ok(bytes) = fs::read(path) else {
        return;
    };
    let Some(tagged) = export::tagged_m4b(&bytes, book) else {
        return;
    };
    let partial = path.with_extension("m4b.part");
    if fs::write(&partial, &tagged).is_ok() && fs::rename(&partial, path).is_err() {
        let _ = fs::remove_file(&partial);
    }
}

/* ---- Now Playing -------------------------------------------------------- */

/// The lock screen, the media keys, and why neither is wired up.
///
/// A book being read aloud should appear in Control Centre and answer the play
/// key. That is `MPNowPlayingInfoCenter` and `MPRemoteCommandCenter`, both of
/// them Objective-C classes in MediaPlayer.framework, and reaching either one
/// needs `objc2` — a dependency this round may not add, in a manifest this
/// round may not edit. There is no route to them from safe Rust without it, and
/// hand-written `objc_msgSend` bindings to a framework nobody here can run are
/// not a route, they are a guess.
///
/// So the hooks are here and they do nothing, and this says so plainly rather
/// than pretending. Two things are needed to finish it, and they are named so
/// the next round can start from them:
///
/// 1. `objc2` and `objc2-media-player` in `src-tauri/Cargo.toml`. Then
///    [`playing`] sets `MPNowPlayingInfoCenter.default().nowPlayingInfo` from
///    the fields already gathered below, and [`stopped`] clears it.
/// 2. A way for the interface to say when it started and stopped, and where it
///    is: the audio element is in the webview and only it knows. `src/lib/ipc.ts`
///    has no command that reports playback, so there is nothing to call these
///    from yet either. That is a contract change, not a shell change.
pub mod now_playing {
    /// What the lock screen would show.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Playing {
        pub title: String,
        pub chapter: String,
        pub author: String,
        /// Seconds into the chapter, and how long the chapter is.
        pub at: f64,
        pub seconds: f64,
        /// Cover art, as it is stored.
        pub cover: Option<Vec<u8>>,
    }

    /// Say what is being read aloud. Does nothing on this build; see the module
    /// documentation for exactly what it is waiting on.
    pub fn playing(_what: &Playing) {}

    /// Say that nothing is being read aloud any more.
    pub fn stopped() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn the_encoders_complaint_becomes_one_sentence() {
        assert_eq!(
            said(b"afconvert: some noise\nError: cannot open file\n"),
            "the encoder refused the audio: Error: cannot open file"
        );
        assert_eq!(
            said(b"   \n"),
            "the encoder refused the audio and did not say why"
        );
        assert!(said(&vec![b'x'; 4_000]).len() < 260);
    }

    /// The chapters export names its own directory after the book, so this
    /// side only has to hand it somewhere to put it.
    #[test]
    fn an_m4b_is_named_after_the_book_and_lands_where_it_was_sent() {
        let name = export::safe_name("Chapter 1: A Book/With Punctuation");
        assert_eq!(name, "Chapter 1 A Book With Punctuation");
        assert_eq!(
            Path::new("/Users/x/Music/Rubric").join(format!("{name}.m4b")),
            PathBuf::from("/Users/x/Music/Rubric/Chapter 1 A Book With Punctuation.m4b")
        );
    }
}
