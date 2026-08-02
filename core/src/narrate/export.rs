//! Getting the audiobook out.
//!
//! The studio left a book in the library as one run of samples per chapter and
//! a table of timings. That is the right shape for reading along and the wrong
//! shape for everything else: a reader who wants their audiobook wants a file,
//! on a disk, that some other program will play.
//!
//! Two ways out, and they are different in kind rather than in quality.
//!
//! **Chapters** is a directory: one WAV per chapter, the cover beside them, and
//! an M3U that names them in order. Nothing is compressed and nothing is
//! interpreted — it is the audio exactly as it was made, in the one container
//! every program on every machine can open. It is written entirely here,
//! because none of it needs anything a Mac has and another computer does not.
//!
//! **M4B** is one file with chapter marks in it, which is what an audiobook
//! actually is to the applications that play them. That needs an AAC encoder,
//! and the only one we may use is the one macOS ships, so the encoding belongs
//! to the shell. What belongs here is everything either side of it: the
//! [`Audiobook`] — the chapter table with its start times, the title, the
//! authors, the cover — and, once the encoder has answered, the arithmetic that
//! puts that table inside the file it produced. Byte work is testable work, and
//! it is tested here rather than guessed at on a machine nobody can run.
//!
//! Character offsets, sample counts and seconds all mean here exactly what they
//! mean everywhere else in the crate: an offset is a character of
//! [`crate::sanitize::text_of`], a sample is one signed 16-bit mono sample, and
//! a second is samples divided by the rate the book was joined at.

use std::fs::{self, File};
use std::io::{Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::narrate::voice::Pcm;
use crate::store::Library;
use crate::{Error, Result};

/* ---- What the reader asked for ------------------------------------------ */

/// How an audiobook leaves the application. Mirrors `AudioExport` in
/// `src/types.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioExport {
    /// One file, with chapter marks and cover art in it.
    M4b,
    /// A directory of numbered WAVs, the cover, and an M3U.
    Chapters,
}

/* ---- The book, as an audiobook ------------------------------------------ */

/// One chapter of the audiobook: where it begins in the whole run of audio and
/// what it is called.
///
/// `start` and `seconds` are of the audiobook, not of the book: a chapter with
/// no audio at all — a plate, a blank leaf — has no mark, because there is
/// nothing for a mark to point at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mark {
    /// Which chapter of the book this is, so the audio can be fetched again.
    pub chapter: usize,
    pub title: String,
    /// Seconds from the start of the whole audiobook.
    pub start: f64,
    pub seconds: f64,
}

/// The cover, as the library kept it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cover {
    pub mime: String,
    pub data: Vec<u8>,
}

impl Cover {
    /// What to call the file. Taken from the media type rather than from the
    /// name the book used, which may be anything at all.
    pub fn extension(&self) -> String {
        let subtype = self
            .mime
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .split(['+', ';'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let plain: String = subtype
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .take(8)
            .collect();
        match plain.as_str() {
            "" => "img".to_string(),
            "jpeg" => "jpg".to_string(),
            other => other.to_string(),
        }
    }

    /// The type an MPEG-4 `covr` entry is tagged with, for the two formats a
    /// cover is ever actually in. Anything else is not put in the file at all:
    /// a cover declared JPEG and holding something else is worse than no cover.
    fn covr_kind(&self) -> Option<u32> {
        match self.mime.to_ascii_lowercase().as_str() {
            "image/jpeg" | "image/jpg" => Some(13),
            "image/png" => Some(14),
            _ => None,
        }
    }
}

/// A whole book as an audiobook: what was rendered, in order, with everything a
/// container needs to describe it.
///
/// Holds no samples. Assembling this reads one small row per chapter, so the
/// interface can be told how long the audiobook is without eight hours of audio
/// coming off the disk to answer.
#[derive(Debug, Clone, PartialEq)]
pub struct Audiobook {
    pub book_id: String,
    pub title: String,
    pub authors: Vec<String>,
    pub language: Option<String>,
    /// The rate the whole book was joined at. The studio renders a book at one
    /// rate throughout, resampling a voice that answers at another, so this is
    /// the rate of every chapter and not merely of the first.
    pub rate: u32,
    pub seconds: f64,
    pub marks: Vec<Mark>,
    pub cover: Option<Cover>,
}

impl Audiobook {
    /// Everything known about `book_id` as an audiobook.
    ///
    /// A book with no audio yet is not an error here: it is an audiobook with
    /// no marks and no seconds, which is the true answer and lets the caller
    /// say so in its own words.
    pub fn of(library: &Library, book_id: &str) -> Result<Audiobook> {
        let manifest = library.manifest(book_id)?;
        let mut marks = Vec::new();
        let mut start = 0.0f64;
        let mut rate = 0u32;

        for chapter in library.narrated_chapters(book_id)? {
            let Some(rendered) = library.narration(book_id, chapter)? else {
                continue;
            };
            if rate == 0 {
                rate = rendered.rate;
            }
            let title = chapter_title(&manifest, chapter);
            marks.push(Mark {
                chapter,
                title,
                start,
                seconds: rendered.seconds,
            });
            start += rendered.seconds;
        }

        Ok(Audiobook {
            book_id: book_id.to_string(),
            title: named(&manifest.meta.title),
            authors: manifest
                .meta
                .authors
                .iter()
                .map(|author| author.trim().to_string())
                .filter(|author| !author.is_empty())
                .collect(),
            language: manifest.meta.language.clone(),
            rate: if rate == 0 { FALLBACK_RATE } else { rate },
            seconds: start,
            marks,
            cover: library
                .cover(book_id)?
                .map(|(mime, data)| Cover { mime, data }),
        })
    }

    /// Nothing has been rendered, so there is nothing to write.
    pub fn is_empty(&self) -> bool {
        self.marks.is_empty()
    }

    /// The authors as one line, which is what every audio container has room
    /// for. Empty when the book names nobody.
    pub fn by_line(&self) -> String {
        self.authors.join(", ")
    }

    /// The chapter table as taggers and encoders read it: one line per chapter,
    /// `HH:MM:SS.mmm` then the chapter's name.
    ///
    /// This is the same table that goes into the M4B, written out in the form a
    /// person can also read. It is left beside a chapters export so nothing
    /// about where the chapters fall is only inside a binary.
    pub fn chapter_table(&self) -> String {
        let mut out = String::new();
        for mark in &self.marks {
            out.push_str(&timestamp(mark.start));
            out.push(' ');
            out.push_str(&mark.title);
            out.push('\n');
        }
        out
    }

    /// Total samples at [`Audiobook::rate`], which is what a container header
    /// has to declare.
    fn samples(&self) -> u64 {
        self.marks
            .iter()
            .map(|mark| (mark.seconds * f64::from(self.rate)).round().max(0.0) as u64)
            .sum()
    }
}

/// The chapter's own title, then the one the contents page gives it, then its
/// number. A chapter with no name at all still needs a line in the list.
fn chapter_title(manifest: &crate::BookManifest, chapter: usize) -> String {
    let own = manifest
        .chapter_titles
        .get(chapter)
        .and_then(|title| title.as_deref())
        .map(str::trim)
        .filter(|title| !title.is_empty());
    if let Some(title) = own {
        return title.to_string();
    }
    if let Some(entry) = in_contents(&manifest.toc, chapter) {
        return entry;
    }
    format!("Chapter {}", chapter + 1)
}

/// The first contents entry that points at this chapter, at any depth.
fn in_contents(entries: &[crate::TocEntry], chapter: usize) -> Option<String> {
    for entry in entries {
        if entry.chapter == chapter && !entry.title.trim().is_empty() {
            return Some(entry.title.trim().to_string());
        }
        if let Some(found) = in_contents(&entry.children, chapter) {
            return Some(found);
        }
    }
    None
}

/// A book with no title on it still has to be called something on disk.
fn named(title: &str) -> String {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        "Untitled".to_string()
    } else {
        trimmed.to_string()
    }
}

/// The rate used when a stored chapter somehow carries none. Nothing should
/// reach it; a container with a zero rate in its header is unplayable, so there
/// is a number here rather than a division by zero later.
const FALLBACK_RATE: u32 = 22_050;

/* ---- WAV ---------------------------------------------------------------- */

/// Bytes before the first sample in the files written here. Fixed, because the
/// audio scheme in the shell serves byte ranges out of them and has to know
/// where the samples start without parsing anything.
pub const WAV_HEADER_BYTES: usize = 44;

/// The largest a WAV file may be: its sizes are unsigned 32-bit. Twenty-seven
/// hours of mono at 22.05 kHz, so a book reaches it only if it is very long
/// indeed — but a book that long must be refused rather than truncated.
pub const MAX_WAV_BYTES: u64 = u32::MAX as u64;

/// The 44 bytes in front of `samples` signed 16-bit mono samples at `rate`.
///
/// Canonical RIFF/WAVE with one `fmt ` chunk and one `data` chunk, and no
/// others: every player reads it, and its length never changes, which is what
/// lets a range request be answered by arithmetic.
pub fn wav_header(samples: usize, rate: u32) -> [u8; WAV_HEADER_BYTES] {
    let rate = if rate == 0 { FALLBACK_RATE } else { rate };
    let data = (samples as u64 * 2).min(MAX_WAV_BYTES - WAV_HEADER_BYTES as u64) as u32;
    let mut out = [0u8; WAV_HEADER_BYTES];
    out[0..4].copy_from_slice(b"RIFF");
    out[4..8].copy_from_slice(&(36u32.saturating_add(data)).to_le_bytes());
    out[8..12].copy_from_slice(b"WAVE");
    out[12..16].copy_from_slice(b"fmt ");
    out[16..20].copy_from_slice(&16u32.to_le_bytes());
    // 1: linear PCM. 1 channel, because a narrator has one mouth.
    out[20..22].copy_from_slice(&1u16.to_le_bytes());
    out[22..24].copy_from_slice(&1u16.to_le_bytes());
    out[24..28].copy_from_slice(&rate.to_le_bytes());
    out[28..32].copy_from_slice(&rate.saturating_mul(2).to_le_bytes());
    // Block align: two bytes per frame. Sixteen bits per sample.
    out[32..34].copy_from_slice(&2u16.to_le_bytes());
    out[34..36].copy_from_slice(&16u16.to_le_bytes());
    out[36..40].copy_from_slice(b"data");
    out[40..44].copy_from_slice(&data.to_le_bytes());
    out
}

/// One run of audio as a whole WAV file.
pub fn wav(pcm: &Pcm) -> Vec<u8> {
    let mut out = Vec::with_capacity(WAV_HEADER_BYTES + pcm.samples.len() * 2);
    out.extend_from_slice(&wav_header(pcm.samples.len(), pcm.rate));
    out.extend_from_slice(&samples_le(&pcm.samples));
    out
}

/// Samples as the little-endian bytes a WAV `data` chunk holds.
pub fn samples_le(samples: &[i16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

/* ---- The chapters export ------------------------------------------------ */

/// Write the whole audiobook into `into` as a directory of WAVs.
///
/// The directory is named after the book and holds one file per rendered
/// chapter, numbered so they sort in reading order and named after the chapter
/// itself; the cover, in the format it was stored in; an M3U that names every
/// track in order with its length; and the chapter table as text, so where the
/// chapters fall is written somewhere a person can read.
///
/// Answers the directory it made.
pub fn write_chapters(library: &Library, book: &Audiobook, into: &Path) -> Result<PathBuf> {
    if book.is_empty() {
        return Err(nothing_rendered());
    }
    let dir = into.join(safe_name(&book.title));
    fs::create_dir_all(&dir)?;

    let mut playlist = String::from("#EXTM3U\n");
    for (place, mark) in book.marks.iter().enumerate() {
        let file = track_name(place, book.marks.len(), &mark.title);
        let Some(audio) = library.audio(&book.book_id, mark.chapter)? else {
            continue;
        };
        write_atomically(&dir.join(&file), &wav(&audio))?;
        playlist.push_str(&format!(
            "#EXTINF:{},{}\n{}\n",
            mark.seconds.round().max(0.0) as u64,
            mark.title,
            file
        ));
    }

    if let Some(cover) = &book.cover {
        write_atomically(
            &dir.join(format!("cover.{}", cover.extension())),
            &cover.data,
        )?;
    }
    write_atomically(
        &dir.join(format!("{}.m3u", safe_name(&book.title))),
        playlist.as_bytes(),
    )?;
    write_atomically(&dir.join("chapters.txt"), book.chapter_table().as_bytes())?;
    Ok(dir)
}

/// One track's filename: its place in the book, then its name.
///
/// Numbered to the width the whole book needs, so a hundred-chapter book still
/// sorts correctly in a file panel that sorts as text — which is all of them.
fn track_name(place: usize, of: usize, title: &str) -> String {
    let width = of.to_string().len().max(2);
    format!(
        "{:0width$} {}.wav",
        place + 1,
        safe_name(title),
        width = width
    )
}

/* ---- The whole book as one file ----------------------------------------- */

/// Write every chapter, in order, as one continuous WAV at `path`.
///
/// This is what an encoder is handed: chapter boundaries are carried by the
/// [`Audiobook`]'s marks, not by the audio, so the file is one unbroken run.
///
/// One chapter is in memory at a time. A whole audiobook is gigabytes as
/// samples and the machine writing it is also drawing a page.
pub fn write_wav(library: &Library, book: &Audiobook, path: &Path) -> Result<()> {
    if book.is_empty() {
        return Err(nothing_rendered());
    }
    if book.samples().saturating_mul(2) + WAV_HEADER_BYTES as u64 > MAX_WAV_BYTES {
        return Err(Error::Io(std::io::Error::other(
            "this book is longer than a single audio file can hold; \
             write it out as chapters instead",
        )));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let mut file = File::create(path)?;
    file.write_all(&wav_header(0, book.rate))?;
    let mut samples = 0usize;
    for mark in &book.marks {
        let Some(audio) = library.audio(&book.book_id, mark.chapter)? else {
            continue;
        };
        file.write_all(&samples_le(&audio.samples))?;
        samples += audio.samples.len();
    }
    // The header could not be written first: how long the book is is only known
    // once it has all been written.
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&wav_header(samples, book.rate))?;
    file.flush()?;
    Ok(())
}

/// A file is written beside its destination and moved into place, so a run that
/// stops half way leaves no half a chapter looking like a whole one.
fn write_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    let partial = path.with_extension("part");
    fs::write(&partial, bytes)?;
    fs::rename(&partial, path)?;
    Ok(())
}

fn nothing_rendered() -> Error {
    Error::Io(std::io::Error::other(
        "this book has not been read aloud yet",
    ))
}

/* ---- Names and times ---------------------------------------------------- */

/// A title as a filename: everything a file system or a file panel would take
/// badly, taken out.
///
/// Deliberately conservative — a colon is legal in a Mac filename and is shown
/// as a slash in the Finder, which is not what anybody meant by their chapter
/// title.
pub fn safe_name(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut spaced = false;
    for ch in title.chars() {
        let keep = match ch {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if keep == ' ' {
            spaced = !out.is_empty();
            continue;
        }
        if spaced {
            out.push(' ');
            spaced = false;
        }
        out.push(keep);
    }
    // Trailing dots and leading ones both confuse something: a leading dot
    // hides the file, a trailing one is dropped by some file systems.
    let trimmed: String = out.trim_matches('.').trim().chars().take(72).collect();
    let trimmed = trimmed.trim().trim_matches('.').trim().to_string();
    if trimmed.is_empty() {
        "Untitled".to_string()
    } else {
        trimmed
    }
}

/// Seconds as `HH:MM:SS.mmm`, which is how every chapter table writes them.
pub fn timestamp(seconds: f64) -> String {
    let total = if seconds.is_finite() && seconds > 0.0 {
        seconds
    } else {
        0.0
    };
    let millis = (total * 1_000.0).round() as u64;
    let hours = millis / 3_600_000;
    let minutes = millis / 60_000 % 60;
    let secs = millis / 1_000 % 60;
    format!("{hours:02}:{minutes:02}:{secs:02}.{:03}", millis % 1_000)
}

/* ---- The M4B's chapter table, put into the file ------------------------- */

/// Put the chapter marks, the tags and the cover art into an MPEG-4 file.
///
/// The encoder that made `file` — `afconvert`, which is the only AAC encoder we
/// may use — writes audio and nothing else. Everything that makes the result an
/// audiobook rather than a long song is added here: a Nero chapter list, the
/// title and the authors, the cover, and the media kind that tells a player
/// this is a book and it should remember where the reader stopped.
///
/// Answers `None` rather than a damaged file. Every step that could be wrong —
/// an unfamiliar layout, an offset table that will not shift, a result that
/// does not parse back — gives up, and the caller keeps the encoder's own file,
/// which plays perfectly well without chapters. A corrupt audiobook is a worse
/// outcome than an audiobook with no marks in it.
///
/// What this does not write is a QuickTime chapter *track*, which is the form
/// Apple's own players read and which needs a second track muxed into the media
/// data. `chpl` is what ffmpeg, VLC, and the audiobook players people actually
/// use read.
pub fn tagged_m4b(file: &[u8], book: &Audiobook) -> Option<Vec<u8>> {
    let top = atoms(file, 0, file.len())?;
    let moov = top.iter().find(|atom| &atom.kind == b"moov")?;
    let children = atoms(file, moov.body, moov.end)?;
    let held = children.iter().find(|atom| &atom.kind == b"udta");

    let mut body = Vec::with_capacity(moov.end - moov.body + 4_096);
    for child in &children {
        if held.is_none_or(|udta| udta.start != child.start) {
            body.extend_from_slice(&file[child.start..child.end]);
        }
    }
    body.extend(user_data(
        held.map(|udta| &file[udta.body..udta.end]),
        book,
    )?);
    let rebuilt = wrap(b"moov", &body)?;

    let delta = i64::try_from(rebuilt.len()).ok()? - i64::try_from(moov.end - moov.start).ok()?;
    let mut out = Vec::with_capacity(file.len() + body.len());
    out.extend_from_slice(&file[..moov.start]);
    let at = out.len();
    out.extend_from_slice(&rebuilt);
    out.extend_from_slice(&file[moov.end..]);

    // Chunk offsets are absolute positions in the file. Everything that sat at
    // or after the old `moov` has just moved by `delta`; everything before it
    // has not. Nothing points inside `moov` itself, so the one comparison
    // covers both layouts — the encoder may put the index before the audio or
    // after it, and both are ordinary.
    if delta != 0
        && !shift_offsets(
            &mut out,
            at + 8,
            at + rebuilt.len(),
            moov.start as u64,
            delta,
        )
    {
        return None;
    }

    // Read back what was written. An MPEG-4 file whose atoms no longer tile it
    // exactly is not one we are willing to hand to a reader.
    let written = atoms(&out, 0, out.len())?;
    let check = written.iter().find(|atom| &atom.kind == b"moov")?;
    atoms(&out, check.body, check.end)?;
    Some(out)
}

/// One atom, as a span of the file. `body` is the first byte after the header,
/// which is eight bytes normally and sixteen for the 64-bit form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Atom {
    kind: [u8; 4],
    start: usize,
    body: usize,
    end: usize,
}

/// The atoms between `from` and `to`, which must tile that span exactly.
///
/// `None` for anything that does not: a truncated file, a size that runs past
/// its parent, trailing bytes that belong to no atom. Every one of those is a
/// file we decline to rewrite.
fn atoms(bytes: &[u8], from: usize, to: usize) -> Option<Vec<Atom>> {
    let mut at = from;
    let mut out = Vec::new();
    while at < to {
        if at + 8 > to {
            return None;
        }
        let size = u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
        let kind: [u8; 4] = bytes.get(at + 4..at + 8)?.try_into().ok()?;
        let (body, end) = match size {
            // Zero means "to the end of the enclosing span", which is legal for
            // the last atom of a file.
            0 => (at + 8, to),
            1 => {
                let large = u64::from_be_bytes(bytes.get(at + 8..at + 16)?.try_into().ok()?);
                (at + 16, at.checked_add(usize::try_from(large).ok()?)?)
            }
            _ => (at + 8, at.checked_add(size)?),
        };
        if end > to || body > end {
            return None;
        }
        out.push(Atom {
            kind,
            start: at,
            body,
            end,
        });
        at = end;
    }
    (at == to).then_some(out)
}

/// Atoms that hold other atoms and may hold a chunk offset table under them.
/// `meta` is deliberately absent: it carries four bytes of its own before its
/// children, and nothing we need to shift is inside one.
const CONTAINERS: &[&[u8; 4]] = &[b"moov", b"trak", b"mdia", b"minf", b"stbl", b"edts"];

/// Add `delta` to every chunk offset at or after `floor`, in the atoms between
/// `from` and `to`. False if any table is malformed or any offset would leave
/// the range its field can hold, in which case nothing may be written.
fn shift_offsets(bytes: &mut [u8], from: usize, to: usize, floor: u64, delta: i64) -> bool {
    let Some(children) = atoms(bytes, from, to) else {
        return false;
    };
    for child in children {
        let moved = match &child.kind {
            b"stco" => shift_table(bytes, child, 4, floor, delta),
            b"co64" => shift_table(bytes, child, 8, floor, delta),
            kind if CONTAINERS.contains(&kind) => {
                shift_offsets(bytes, child.body, child.end, floor, delta)
            }
            _ => true,
        };
        if !moved {
            return false;
        }
    }
    true
}

/// One `stco` or `co64` table shifted. `width` is four bytes per entry or
/// eight, which is the only difference between the two atoms.
fn shift_table(bytes: &mut [u8], atom: Atom, width: usize, floor: u64, delta: i64) -> bool {
    let Some(head) = atom.body.checked_add(8) else {
        return false;
    };
    if head > atom.end {
        return false;
    }
    let Some(count) = bytes
        .get(atom.body + 4..atom.body + 8)
        .and_then(|four| four.try_into().ok())
        .map(u32::from_be_bytes)
    else {
        return false;
    };
    let Some(span) = (count as usize).checked_mul(width) else {
        return false;
    };
    if head.checked_add(span).is_none_or(|end| end > atom.end) {
        return false;
    }
    for entry in 0..count as usize {
        let at = head + entry * width;
        let Some(field) = bytes.get_mut(at..at + width) else {
            return false;
        };
        let value = match width {
            4 => match field.try_into().ok().map(u32::from_be_bytes) {
                Some(value) => u64::from(value),
                None => return false,
            },
            _ => match field.try_into().ok().map(u64::from_be_bytes) {
                Some(value) => value,
                None => return false,
            },
        };
        if value < floor {
            continue;
        }
        let Some(moved) = value.checked_add_signed(delta) else {
            return false;
        };
        if width == 4 {
            let Ok(narrow) = u32::try_from(moved) else {
                return false;
            };
            field.copy_from_slice(&narrow.to_be_bytes());
        } else {
            field.copy_from_slice(&moved.to_be_bytes());
        }
    }
    true
}

/// An atom around a payload.
fn wrap(kind: &[u8; 4], payload: &[u8]) -> Option<Vec<u8>> {
    let size = u32::try_from(payload.len().checked_add(8)?).ok()?;
    let mut out = Vec::with_capacity(payload.len() + 8);
    out.extend_from_slice(&size.to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    Some(out)
}

/// The `udta` that goes into `moov`: whatever the encoder already put there,
/// less the two things we are about to write, plus the chapter list and the
/// tags.
fn user_data(held: Option<&[u8]>, book: &Audiobook) -> Option<Vec<u8>> {
    let mut payload = Vec::new();
    if let Some(bytes) = held {
        for child in atoms(bytes, 0, bytes.len())? {
            if &child.kind != b"chpl" && &child.kind != b"meta" {
                payload.extend_from_slice(&bytes[child.start..child.end]);
            }
        }
    }
    payload.extend(chapter_list(book)?);
    payload.extend(metadata(book)?);
    wrap(b"udta", &payload)
}

/// One hundred nanoseconds is the unit a `chpl` start time is written in.
const CHPL_TICKS: f64 = 10_000_000.0;

/// The Nero chapter list: version one, then one entry per chapter holding where
/// it starts and what it is called.
fn chapter_list(book: &Audiobook) -> Option<Vec<u8>> {
    let mut payload = vec![1u8, 0, 0, 0, 0];
    payload.extend_from_slice(&u32::try_from(book.marks.len()).ok()?.to_be_bytes());
    for mark in &book.marks {
        let at = (mark.start.max(0.0) * CHPL_TICKS).round() as u64;
        payload.extend_from_slice(&at.to_be_bytes());
        // The title is a counted string, so it is one byte long at most 255,
        // cut on a character boundary rather than through one.
        let mut title = String::new();
        for ch in mark.title.chars() {
            if title.len() + ch.len_utf8() > 255 {
                break;
            }
            title.push(ch);
        }
        payload.push(title.len() as u8);
        payload.extend_from_slice(title.as_bytes());
    }
    wrap(b"chpl", &payload)
}

/// The iTunes-style `meta` atom: a handler that says what kind of metadata this
/// is, and the list itself.
fn metadata(book: &Audiobook) -> Option<Vec<u8>> {
    let mut items = Vec::new();
    items.extend(text_item(b"\xa9nam", &book.title)?);
    items.extend(text_item(b"\xa9alb", &book.title)?);
    let by = book.by_line();
    if !by.is_empty() {
        items.extend(text_item(b"\xa9ART", &by)?);
        items.extend(text_item(b"aART", &by)?);
    }
    if let Some(cover) = &book.cover {
        if let Some(kind) = cover.covr_kind() {
            items.extend(wrap(b"covr", &data(kind, &cover.data)?)?);
        }
    }
    // Media kind 2 is Audiobook, which is what makes a player keep the reader's
    // place in it and file it with the books rather than with the music.
    items.extend(wrap(b"stik", &data(21, &[2u8])?)?);

    let mut payload = vec![0u8; 4];
    payload.extend_from_slice(HDLR);
    payload.extend(wrap(b"ilst", &items)?);
    wrap(b"meta", &payload)
}

/// The handler atom every iTunes-style `meta` begins with: metadata of the
/// `mdir` kind, written by `appl`, with an empty name.
const HDLR: &[u8] = &[
    0x00, 0x00, 0x00, 0x21, b'h', b'd', b'l', b'r', 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    b'm', b'd', b'i', b'r', b'a', b'p', b'p', b'l', 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00,
];

/// The `data` atom inside a metadata item: what kind of value this is, then the
/// value. Type 1 is UTF-8 text, 13 a JPEG, 14 a PNG, 21 a signed integer.
fn data(kind: u32, value: &[u8]) -> Option<Vec<u8>> {
    let mut payload = Vec::with_capacity(value.len() + 8);
    payload.extend_from_slice(&kind.to_be_bytes());
    payload.extend_from_slice(&0u32.to_be_bytes());
    payload.extend_from_slice(value);
    wrap(b"data", &payload)
}

fn text_item(name: &[u8; 4], text: &str) -> Option<Vec<u8>> {
    wrap(name, &data(1, text.as_bytes())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BookMeta, Chapter, ParsedBook, TocEntry};
    use crate::narrate::studio::Timing;

    fn book(chapters: Vec<(&str, &str)>) -> ParsedBook {
        ParsedBook {
            meta: BookMeta {
                title: "The Hunting of the Snark".to_string(),
                authors: vec!["Lewis Carroll".to_string(), " ".to_string()],
                language: Some("en".to_string()),
                publisher: None,
                description: None,
                published: None,
                identifier: None,
            },
            format: crate::Format::Epub,
            toc: vec![TocEntry {
                title: "Fit the Second".to_string(),
                chapter: 1,
                anchor: None,
                children: vec![],
            }],
            chapters: chapters
                .into_iter()
                .enumerate()
                .map(|(at, (title, html))| Chapter {
                    id: at.to_string(),
                    title: (!title.is_empty()).then(|| title.to_string()),
                    html: html.to_string(),
                })
                .collect(),
            cover: None,
            resources: vec![],
        }
    }

    fn tone(samples: usize, rate: u32) -> Pcm {
        Pcm {
            samples: (0..samples).map(|at| ((at % 200) as i16) * 100).collect(),
            rate,
        }
    }

    /// A library holding one narrated book: three chapters, the middle one a
    /// plate with no audio at all.
    fn narrated() -> (Library, String) {
        let parsed = book(vec![
            ("The Landing", "<p>Just the place for a Snark!</p>"),
            ("", "<p>He had bought a large map.</p>"),
            ("The Baker's Tale", "<p>They roused him with muffins.</p>"),
        ]);
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library.insert(&parsed, "snark.epub", b"").expect("insert");
        for (chapter, samples) in [(0usize, 48_000usize), (2, 24_000)] {
            library
                .set_audio(&id, chapter, "neural:test", &tone(samples, 24_000))
                .expect("audio kept");
            library
                .set_timings(
                    &id,
                    chapter,
                    &[Timing {
                        start: 0,
                        end: 8,
                        at: 0.0,
                        seconds: samples as f64 / 24_000.0,
                    }],
                )
                .expect("timings kept");
        }
        (library, id)
    }

    #[test]
    fn an_audiobook_is_the_chapters_that_have_audio_in_reading_order() {
        let (library, id) = narrated();
        let audiobook = Audiobook::of(&library, &id).expect("an audiobook");

        assert_eq!(audiobook.title, "The Hunting of the Snark");
        assert_eq!(audiobook.authors, vec!["Lewis Carroll".to_string()]);
        assert_eq!(audiobook.by_line(), "Lewis Carroll");
        assert_eq!(audiobook.language.as_deref(), Some("en"));
        assert_eq!(audiobook.rate, 24_000);
        assert!(!audiobook.is_empty());

        let marks: Vec<(usize, &str)> = audiobook
            .marks
            .iter()
            .map(|mark| (mark.chapter, mark.title.as_str()))
            .collect();
        assert_eq!(
            marks,
            vec![(0, "The Landing"), (2, "The Baker's Tale")],
            "the plate has no audio, so it has no mark"
        );
        assert_eq!(audiobook.marks[0].start, 0.0);
        assert!((audiobook.marks[0].seconds - 2.0).abs() < 1e-9);
        assert!((audiobook.marks[1].start - 2.0).abs() < 1e-9);
        assert!((audiobook.seconds - 3.0).abs() < 1e-9);
    }

    #[test]
    fn a_book_with_no_audio_is_an_audiobook_of_nothing_rather_than_an_error() {
        let parsed = book(vec![("One", "<p>Nothing has been read aloud.</p>")]);
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library.insert(&parsed, "quiet.epub", b"").expect("insert");
        let audiobook = Audiobook::of(&library, &id).expect("an audiobook");
        assert!(audiobook.is_empty());
        assert_eq!(audiobook.seconds, 0.0);
        assert_eq!(audiobook.rate, FALLBACK_RATE);
        assert!(audiobook.chapter_table().is_empty());
        assert!(Audiobook::of(&library, "no-such-book").is_err());
    }

    #[test]
    fn a_chapter_with_no_title_is_named_by_the_contents_or_by_its_number() {
        let parsed = book(vec![("", "<p>One.</p>"), ("", "<p>Two.</p>")]);
        let mut library = Library::open_in_memory().expect("library opens");
        let id = library
            .insert(&parsed, "untitled.epub", b"")
            .expect("insert");
        for chapter in 0..2 {
            library
                .set_audio(&id, chapter, "neural:test", &tone(240, 24_000))
                .expect("audio kept");
        }
        let audiobook = Audiobook::of(&library, &id).expect("an audiobook");
        assert_eq!(audiobook.marks[0].title, "Chapter 1");
        assert_eq!(
            audiobook.marks[1].title, "Fit the Second",
            "the contents page names it when the chapter does not"
        );
    }

    #[test]
    fn a_wav_written_here_is_read_back_by_the_decoder_the_product_already_has() {
        let made = tone(1_000, 22_050);
        let file = wav(&made);
        assert_eq!(&file[0..4], b"RIFF");
        assert_eq!(&file[8..12], b"WAVE");
        assert_eq!(file.len(), WAV_HEADER_BYTES + 2_000);

        let read = Pcm::from_wav(&file).expect("our own WAV is a WAV");
        assert_eq!(read.rate, 22_050);
        assert_eq!(read.samples, made.samples);

        // An empty run is still a well-formed file, and a missing rate does not
        // produce a header that divides by zero.
        let empty = wav(&Pcm::default());
        assert_eq!(empty.len(), WAV_HEADER_BYTES);
        let read = Pcm::from_wav(&empty).expect("an empty WAV is a WAV");
        assert!(read.samples.is_empty());
        assert_eq!(read.rate, FALLBACK_RATE);
    }

    #[test]
    fn the_header_says_exactly_how_long_the_samples_are() {
        let head = wav_header(1_000, 24_000);
        assert_eq!(head.len(), WAV_HEADER_BYTES);
        assert_eq!(
            u32::from_le_bytes([head[40], head[41], head[42], head[43]]),
            2_000
        );
        assert_eq!(
            u32::from_le_bytes([head[4], head[5], head[6], head[7]]),
            2_036
        );
        assert_eq!(
            u32::from_le_bytes([head[24], head[25], head[26], head[27]]),
            24_000
        );
        assert_eq!(
            u32::from_le_bytes([head[28], head[29], head[30], head[31]]),
            48_000
        );
    }

    #[test]
    fn the_chapters_export_is_a_directory_a_person_can_read() {
        let (library, id) = narrated();
        let audiobook = Audiobook::of(&library, &id).expect("an audiobook");
        let into = std::env::temp_dir().join(format!("rubric-chapters-{}", std::process::id()));
        let _ = fs::remove_dir_all(&into);
        let dir = write_chapters(&library, &audiobook, &into).expect("written");

        assert_eq!(dir, into.join("The Hunting of the Snark"));
        let mut names: Vec<String> = fs::read_dir(&dir)
            .expect("the directory")
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        assert_eq!(
            names,
            vec![
                "01 The Landing.wav".to_string(),
                "02 The Baker's Tale.wav".to_string(),
                "The Hunting of the Snark.m3u".to_string(),
                "chapters.txt".to_string(),
            ]
        );

        let first = fs::read(dir.join("01 The Landing.wav")).expect("the first track");
        assert_eq!(
            Pcm::from_wav(&first).expect("a WAV").samples.len(),
            48_000,
            "a track holds its own chapter and nothing else"
        );

        let playlist =
            fs::read_to_string(dir.join("The Hunting of the Snark.m3u")).expect("the playlist");
        assert_eq!(
            playlist,
            "#EXTM3U\n\
             #EXTINF:2,The Landing\n01 The Landing.wav\n\
             #EXTINF:1,The Baker's Tale\n02 The Baker's Tale.wav\n"
        );

        let table = fs::read_to_string(dir.join("chapters.txt")).expect("the table");
        assert_eq!(
            table,
            "00:00:00.000 The Landing\n00:00:02.000 The Baker's Tale\n"
        );
        let _ = fs::remove_dir_all(&into);
    }

    #[test]
    fn the_whole_book_is_written_as_one_run_of_audio() {
        let (library, id) = narrated();
        let audiobook = Audiobook::of(&library, &id).expect("an audiobook");
        let path = std::env::temp_dir().join(format!("rubric-whole-{}.wav", std::process::id()));
        write_wav(&library, &audiobook, &path).expect("written");

        let read = Pcm::from_wav(&fs::read(&path).expect("the file")).expect("a WAV");
        assert_eq!(read.rate, 24_000);
        assert_eq!(read.samples.len(), 48_000 + 24_000);
        // The second chapter begins where its mark says it does.
        let at = (audiobook.marks[1].start * 24_000.0).round() as usize;
        assert_eq!(at, 48_000);
        assert_eq!(read.samples[at..at + 4], tone(4, 24_000).samples[..]);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn a_title_becomes_a_filename_that_a_file_panel_will_take() {
        assert_eq!(safe_name("Fit the First"), "Fit the First");
        assert_eq!(safe_name("Chapter 1: The Landing"), "Chapter 1 The Landing");
        assert_eq!(safe_name("A/B"), "A B");
        assert_eq!(safe_name("  spaced   out  "), "spaced out");
        assert_eq!(safe_name(".hidden."), "hidden");
        assert_eq!(safe_name("\u{0}\u{7}"), "Untitled");
        assert_eq!(safe_name(""), "Untitled");
        assert_eq!(safe_name("Глава первая"), "Глава первая");
        assert_eq!(safe_name(&"x".repeat(200)).chars().count(), 72);
    }

    #[test]
    fn a_time_is_written_the_way_a_chapter_table_writes_it() {
        assert_eq!(timestamp(0.0), "00:00:00.000");
        assert_eq!(timestamp(1.5), "00:00:01.500");
        assert_eq!(timestamp(59.999), "00:00:59.999");
        assert_eq!(timestamp(3_600.0), "01:00:00.000");
        assert_eq!(timestamp(7_384.25), "02:03:04.250");
        assert_eq!(timestamp(-4.0), "00:00:00.000");
        assert_eq!(timestamp(f64::NAN), "00:00:00.000");
    }

    #[test]
    fn a_track_is_numbered_to_the_width_the_book_needs() {
        assert_eq!(track_name(0, 3, "One"), "01 One.wav");
        assert_eq!(track_name(9, 120, "Ten"), "010 Ten.wav");
        assert_eq!(track_name(119, 120, "Last"), "120 Last.wav");
    }

    #[test]
    fn the_export_kinds_are_the_words_the_interface_sends() {
        assert_eq!(
            serde_json::to_string(&AudioExport::M4b).expect("serialises"),
            "\"m4b\""
        );
        assert_eq!(
            serde_json::to_string(&AudioExport::Chapters).expect("serialises"),
            "\"chapters\""
        );
        assert_eq!(
            serde_json::from_str::<AudioExport>("\"chapters\"").expect("parses"),
            AudioExport::Chapters
        );
    }

    /* ---- The MPEG-4 side ------------------------------------------------ */

    fn atom_of(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        wrap(kind, payload).expect("an atom")
    }

    /// A file shaped like the encoder's: a brand, an index, and the audio.
    /// `index_first` puts `moov` in front of `mdat`, which is the layout where
    /// every chunk offset has to move when the index grows.
    ///
    /// Answers the file and the two chunk offsets it holds, which address the
    /// first byte of the audio and a byte half way through it.
    fn mpeg4(index_first: bool, audio: &[u8]) -> (Vec<u8>, Vec<u32>) {
        let mut table = vec![0u8, 0, 0, 0];
        table.extend_from_slice(&2u32.to_be_bytes());
        table.extend_from_slice(&[0u8; 8]);
        let stbl = atom_of(b"stbl", &atom_of(b"stco", &table));
        let minf = atom_of(b"minf", &stbl);
        let mdia = atom_of(b"mdia", &minf);
        let trak = atom_of(b"trak", &mdia);
        let mut moov_body = atom_of(b"mvhd", &[0u8; 8]);
        moov_body.extend(trak);
        let moov = atom_of(b"moov", &moov_body);
        let mdat = atom_of(b"mdat", audio);

        let mut file = atom_of(b"ftyp", b"M4B mp42");
        assert_eq!(file.len(), 16);
        let mdat_at = if index_first {
            file.extend_from_slice(&moov);
            let at = file.len();
            file.extend_from_slice(&mdat);
            at
        } else {
            let at = file.len();
            file.extend_from_slice(&mdat);
            file.extend_from_slice(&moov);
            at
        };

        // The offsets are only knowable once the file has been laid out, so
        // they are written into the table now.
        let offsets = vec![(mdat_at + 8) as u32, (mdat_at + 8 + audio.len() / 2) as u32];
        let at = find(&file, b"stco").expect("an offset table") + 16;
        for (entry, offset) in offsets.iter().enumerate() {
            let from = at + entry * 4;
            file[from..from + 4].copy_from_slice(&offset.to_be_bytes());
        }
        (file, offsets)
    }

    /// Where an atom of this kind starts, searched flatly. Only sound because
    /// the fixtures here hold one of each.
    fn find(bytes: &[u8], kind: &[u8; 4]) -> Option<usize> {
        bytes
            .windows(4)
            .position(|window| window == kind)
            .map(|at| at - 4)
    }

    fn offsets_of(file: &[u8]) -> Vec<u32> {
        let at = find(file, b"stco").expect("an offset table") + 8;
        let count = u32::from_be_bytes(file[at + 4..at + 8].try_into().expect("a count")) as usize;
        (0..count)
            .map(|entry| {
                let from = at + 8 + entry * 4;
                u32::from_be_bytes(file[from..from + 4].try_into().expect("an offset"))
            })
            .collect()
    }

    fn audiobook() -> Audiobook {
        Audiobook {
            book_id: "abc".to_string(),
            title: "The Hunting of the Snark".to_string(),
            authors: vec!["Lewis Carroll".to_string()],
            language: Some("en".to_string()),
            rate: 22_050,
            seconds: 90.0,
            marks: vec![
                Mark {
                    chapter: 0,
                    title: "Fit the First".to_string(),
                    start: 0.0,
                    seconds: 30.0,
                },
                Mark {
                    chapter: 1,
                    title: "Fit the Second".to_string(),
                    start: 30.0,
                    seconds: 60.0,
                },
            ],
            cover: Some(Cover {
                mime: "image/png".to_string(),
                data: vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4],
            }),
        }
    }

    #[test]
    fn the_chapter_marks_go_into_the_file_and_the_audio_is_still_where_it_was() {
        let audio: Vec<u8> = (0..64u8).collect();
        let (file, before) = mpeg4(true, &audio);
        assert_eq!(offsets_of(&file), before);

        let tagged = tagged_m4b(&file, &audiobook()).expect("a tagged file");
        assert!(tagged.len() > file.len());

        // Every atom still tiles the file, which is the whole of what a player
        // needs before it will open it.
        let top = atoms(&tagged, 0, tagged.len()).expect("the file parses");
        let kinds: Vec<[u8; 4]> = top.iter().map(|atom| atom.kind).collect();
        assert_eq!(kinds, vec![*b"ftyp", *b"moov", *b"mdat"]);

        // The audio did not move in the file; the offsets that address it did.
        let mdat = top
            .iter()
            .find(|atom| &atom.kind == b"mdat")
            .expect("audio");
        assert_eq!(&tagged[mdat.body..mdat.end], &audio[..]);
        let after = offsets_of(&tagged);
        let delta = (tagged.len() - file.len()) as u32;
        assert_eq!(
            after,
            before
                .iter()
                .map(|offset| offset + delta)
                .collect::<Vec<_>>()
        );
        for (entry, offset) in after.iter().enumerate() {
            assert_eq!(
                tagged[*offset as usize],
                audio[(before[entry] - before[0]) as usize],
                "offset {entry} still lands on the byte of audio it did"
            );
        }
    }

    #[test]
    fn an_index_that_follows_the_audio_needs_no_offset_moved() {
        let audio: Vec<u8> = (0..64u8).collect();
        let (file, before) = mpeg4(false, &audio);
        let tagged = tagged_m4b(&file, &audiobook()).expect("a tagged file");
        assert_eq!(
            offsets_of(&tagged),
            before,
            "the audio is in front of the index, so nothing it points at moved"
        );
        let top = atoms(&tagged, 0, tagged.len()).expect("the file parses");
        let kinds: Vec<[u8; 4]> = top.iter().map(|atom| atom.kind).collect();
        assert_eq!(kinds, vec![*b"ftyp", *b"mdat", *b"moov"]);
    }

    #[test]
    fn the_chapter_list_says_where_every_chapter_starts_and_what_it_is_called() {
        let (file, _) = mpeg4(true, &(0..64u8).collect::<Vec<u8>>());
        let tagged = tagged_m4b(&file, &audiobook()).expect("a tagged file");

        let at = find(&tagged, b"chpl").expect("a chapter list") + 8;
        assert_eq!(
            tagged[at], 1,
            "version one, which is the one with 64-bit times"
        );
        let count = u32::from_be_bytes(tagged[at + 5..at + 9].try_into().expect("a count"));
        assert_eq!(count, 2);

        let mut read = at + 9;
        let mut found = Vec::new();
        for _ in 0..count {
            let start = u64::from_be_bytes(tagged[read..read + 8].try_into().expect("a start"));
            let length = tagged[read + 8] as usize;
            let title =
                String::from_utf8(tagged[read + 9..read + 9 + length].to_vec()).expect("a title");
            found.push((start, title));
            read += 9 + length;
        }
        assert_eq!(
            found,
            vec![
                (0u64, "Fit the First".to_string()),
                (300_000_000u64, "Fit the Second".to_string()),
            ]
        );
    }

    #[test]
    fn the_title_the_authors_and_the_cover_are_written_as_tags() {
        let (file, _) = mpeg4(true, &(0..64u8).collect::<Vec<u8>>());
        let tagged = tagged_m4b(&file, &audiobook()).expect("a tagged file");

        let ilst = find(&tagged, b"ilst").expect("a tag list");
        let end =
            ilst + u32::from_be_bytes(tagged[ilst..ilst + 4].try_into().expect("a size")) as usize;
        let items = atoms(&tagged, ilst + 8, end).expect("the tags parse");
        let kinds: Vec<[u8; 4]> = items.iter().map(|item| item.kind).collect();
        assert_eq!(
            kinds,
            vec![
                *b"\xa9nam",
                *b"\xa9alb",
                *b"\xa9ART",
                *b"aART",
                *b"covr",
                *b"stik"
            ]
        );

        let value = |kind: &[u8; 4]| {
            let item = items.iter().find(|item| &item.kind == kind).expect("a tag");
            // Each item holds one `data` atom: four bytes of type, four
            // reserved, then the value.
            tagged[item.body + 16..item.end].to_vec()
        };
        assert_eq!(value(b"\xa9nam"), b"The Hunting of the Snark".to_vec());
        assert_eq!(value(b"\xa9ART"), b"Lewis Carroll".to_vec());
        assert_eq!(value(b"covr"), vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4]);
        assert_eq!(value(b"stik"), vec![2], "filed as an audiobook");

        // And the cover is declared as what it actually is.
        let covr = items
            .iter()
            .find(|item| &item.kind == b"covr")
            .expect("art");
        assert_eq!(
            u32::from_be_bytes(
                tagged[covr.body + 8..covr.body + 12]
                    .try_into()
                    .expect("a kind")
            ),
            14,
            "a PNG"
        );
    }

    #[test]
    fn a_file_we_do_not_understand_is_left_alone() {
        let book = audiobook();
        assert!(tagged_m4b(b"", &book).is_none());
        assert!(tagged_m4b(b"not an mpeg-4 file at all", &book).is_none());

        // A size that runs past the end of the file.
        let mut lying = atom_of(b"moov", &[0u8; 8]);
        lying[3] = 0xFF;
        assert!(tagged_m4b(&lying, &book).is_none());

        // A well-formed file with no index in it is not one we can tag.
        let (whole, _) = mpeg4(true, &[1, 2, 3, 4]);
        let mdat_only = &whole[16 + 56..];
        assert!(atoms(mdat_only, 0, mdat_only.len()).is_some());
        assert!(tagged_m4b(mdat_only, &book).is_none());
    }

    #[test]
    fn tagging_a_file_twice_does_not_write_the_chapters_twice() {
        let (file, _) = mpeg4(true, &(0..64u8).collect::<Vec<u8>>());
        let book = audiobook();
        let once = tagged_m4b(&file, &book).expect("tagged");
        let twice = tagged_m4b(&once, &book).expect("tagged again");
        assert_eq!(once, twice, "the second pass replaces what the first wrote");

        let lists = twice.windows(4).filter(|window| *window == b"chpl").count();
        assert_eq!(lists, 1);
    }

    #[test]
    fn a_cover_in_a_format_no_container_names_is_left_out_rather_than_mislabelled() {
        let mut book = audiobook();
        book.cover = Some(Cover {
            mime: "image/webp".to_string(),
            data: vec![b'R', b'I', b'F', b'F'],
        });
        let (file, _) = mpeg4(true, &[1, 2, 3, 4]);
        let tagged = tagged_m4b(&file, &book).expect("tagged");
        assert!(
            !tagged.windows(4).any(|window| window == b"covr"),
            "no cover is better than a WebP called a JPEG"
        );
        assert_eq!(book.cover.as_ref().expect("a cover").extension(), "webp");
    }

    #[test]
    fn a_cover_is_named_after_what_it_actually_is() {
        let cover = |mime: &str| Cover {
            mime: mime.to_string(),
            data: vec![],
        };
        assert_eq!(cover("image/jpeg").extension(), "jpg");
        assert_eq!(cover("image/png").extension(), "png");
        assert_eq!(cover("image/svg+xml").extension(), "svg");
        assert_eq!(cover("image/png; charset=binary").extension(), "png");
        assert_eq!(cover("").extension(), "img");
        assert_eq!(cover("image/x-y-z-w-x-y-z").extension(), "xyzwxyz");
    }

    #[test]
    fn a_chapter_title_longer_than_a_counted_string_is_cut_between_characters() {
        let mut book = audiobook();
        book.marks[0].title = "Глава".repeat(60);
        let list = chapter_list(&book).expect("a chapter list");
        let length = list[8 + 5 + 4 + 8] as usize;
        assert!(length <= 255);
        let title = &list[8 + 5 + 4 + 9..8 + 5 + 4 + 9 + length];
        assert!(
            std::str::from_utf8(title).is_ok(),
            "a title is cut between characters, not through one"
        );
    }
}
