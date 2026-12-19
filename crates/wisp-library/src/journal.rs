//! Crash-safe live meeting journal. Used only when the user has enabled saving.
//!
//! A writer owns the process lock on `.pending`, leaving transcript.jsonl readable as it grows.
//! On a crash the kernel releases the lock, but the marker survives. A caller removes it only
//! after the Markdown file and the SQLite entry have both been committed.

use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use wisp_core::export::{format_markdown_with_aliases, normalize_speaker_name};
use wisp_core::{AudioSourceKind, MeetingMeta, SegmentStatus, SpeakerId, TranscriptSegment};

pub mod minutes;

const META: &str = "metadata.json";
const LOG: &str = "transcript.jsonl";
const MARKDOWN: &str = "transcript.md";
const PENDING: &str = ".pending";

/// A speaker number is local to one meeting. The original IDs in the log never change.
pub type Aliases = BTreeMap<u32, String>;

#[derive(Serialize, Deserialize)]
struct Metadata {
    id: String,
    started_at_ms: i64,
    title: Option<String>,
    date: Option<String>,
    engine: Option<String>,
    language: Option<String>,
    summary: Option<String>,
    #[serde(default)]
    aliases: Aliases,
}

impl Metadata {
    fn write(&self, dir: &Path) -> io::Result<()> {
        replace(dir, META, &serde_json::to_vec_pretty(self)?)
    }

    fn read(dir: &Path, expected: &str) -> io::Result<Self> {
        let data: Self = serde_json::from_reader(File::open(checked(dir.join(META))?)?)
            .map_err(io::Error::other)?;
        if data.id != expected {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "meeting ID mismatch",
            ));
        }
        Ok(data)
    }
}

#[derive(Serialize, Deserialize)]
struct Line {
    source: String,
    id: u64,
    start_ms: u64,
    end_ms: u64,
    speaker: Option<u32>,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    aux_text: Option<String>,
}

impl Line {
    fn segment(self) -> Option<TranscriptSegment> {
        let kind = match self.source.as_str() {
            "mic" => AudioSourceKind::Microphone,
            "system" => AudioSourceKind::System,
            "file" => AudioSourceKind::File,
            _ => return None,
        };
        if self.text.trim().is_empty()
            || self.start_ms > self.end_ms
            || self.end_ms > i64::MAX as u64
        {
            return None;
        }
        let mut segment = TranscriptSegment::new(
            self.id,
            self.text,
            Duration::from_millis(self.start_ms)..Duration::from_millis(self.end_ms),
            kind,
        );
        segment.status = SegmentStatus::Final;
        segment.speaker = self.speaker.map(SpeakerId);
        segment.aux_text = self.aux_text;
        Some(segment)
    }
}

/// One open, append-only log. Use only on the persistence worker, never the audio thread.
pub struct Journal {
    dir: PathBuf,
    metadata: Metadata,
    log: File,
    _lock: File,
    seen: HashSet<(AudioSourceKind, u64)>,
}

impl Journal {
    /// Starts a fresh session. Even a finished meeting's ID cannot be reused.
    pub fn create(
        root: &Path,
        id: &str,
        started_at_ms: i64,
        meta: &MeetingMeta,
    ) -> io::Result<Self> {
        let dir = directory(root, id)?;
        fs::create_dir_all(root)?;
        fs::create_dir(&dir)?;
        let metadata = Metadata {
            id: id.into(),
            started_at_ms,
            title: meta.title.clone(),
            date: meta.date.clone(),
            engine: meta.engine.clone(),
            language: meta.language.clone(),
            summary: meta.summary.clone(),
            aliases: Aliases::new(),
        };
        let log = File::create_new(dir.join(LOG))?;
        metadata.write(&dir)?;
        let lock = marker(&dir, true)?;
        sync_dir(&dir)?;
        sync_dir(root)?;
        Ok(Self {
            dir,
            metadata,
            log,
            _lock: lock,
            seen: HashSet::new(),
        })
    }

    pub fn id(&self) -> &str {
        &self.metadata.id
    }

    /// True only after a complete, previously unseen Final has reached disk.
    pub fn append(&mut self, segment: &TranscriptSegment) -> io::Result<bool> {
        let key = (segment.source, segment.id);
        if segment.status != SegmentStatus::Final
            || segment.text.trim().is_empty()
            || self.seen.contains(&key)
        {
            return Ok(false);
        }
        let source = match segment.source {
            AudioSourceKind::Microphone => "mic",
            AudioSourceKind::System => "system",
            AudioSourceKind::File => "file",
            _ => {
                return Err(io::Error::new(
                    ErrorKind::InvalidInput,
                    "unknown audio source",
                ))
            }
        };
        if segment.end < segment.start || segment.end.as_millis() > i64::MAX as u128 {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "invalid transcript timestamps",
            ));
        }
        let mut bytes = serde_json::to_vec(&Line {
            id: segment.id,
            start_ms: segment.start.as_millis() as u64,
            end_ms: segment.end.as_millis() as u64,
            source: source.into(),
            speaker: segment.speaker.map(|id| id.0),
            text: segment.text.clone(),
            aux_text: segment.aux_text.clone(),
        })?;
        bytes.push(b'\n');
        self.log.write_all(&bytes)?;
        self.log.sync_data()?;
        self.seen.insert(key);
        Ok(true)
    }

    pub fn set_aliases(&mut self, names: &Aliases) -> io::Result<()> {
        self.metadata.aliases = normalized(names);
        self.metadata.write(&self.dir)
    }

    /// Generates the Markdown from the same on-disk state used by crash recovery.
    pub fn finish(self) -> io::Result<Snapshot> {
        let snapshot = render(&self.dir, self.id())?;
        drop(self);
        if snapshot.segments.is_empty() {
            snapshot.mark_complete()?;
        }
        Ok(snapshot)
    }
}

/// A validated, timestamp-sorted meeting ready to project into the Library.
pub struct Snapshot {
    pub id: String,
    pub started_at_ms: i64,
    pub meta: MeetingMeta,
    pub aliases: Aliases,
    pub segments: Vec<TranscriptSegment>,
    pub markdown_path: PathBuf,
    pub damaged_lines: usize,
    dir: PathBuf,
}

impl Snapshot {
    /// Acknowledge after a successful database transaction. Safe to call again.
    pub fn mark_complete(&self) -> io::Result<()> {
        match marker(&self.dir, false) {
            Ok(_lock) => clear_marker(&self.dir),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }
}

/// Returns recoverable session IDs. Another instance's running session is never recovered.
pub fn pending(root: &Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut ids = Vec::new();
    for item in entries {
        let item = item?;
        if !item.file_type()?.is_dir() {
            continue;
        }
        let Ok(id) = item.file_name().into_string() else {
            continue;
        };
        let Ok(dir) = directory(root, &id) else {
            continue;
        };
        if !fs::symlink_metadata(dir.join(PENDING)).is_ok_and(|m| m.is_file()) {
            continue;
        }
        match marker(&dir, false) {
            Ok(_) => ids.push(id),
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::WouldBlock) => (),
            // Have recover() report this meeting's error without blocking unaffected sessions.
            Err(_) => ids.push(id),
        }
    }
    ids.sort();
    Ok(ids)
}

/// Rebuild an interrupted session without modifying its source log.
pub fn recover(root: &Path, id: &str) -> io::Result<Snapshot> {
    let dir = directory(root, id)?;
    let _lock = marker(&dir, false)?;
    let snapshot = render(&dir, id)?;
    if snapshot.segments.is_empty() {
        clear_marker(&dir)?;
    }
    Ok(snapshot)
}

fn render(dir: &Path, id: &str) -> io::Result<Snapshot> {
    let snap = read_snapshot(dir, id)?;
    write_markdown(&snap)?;
    Ok(snap)
}

fn write_markdown(snap: &Snapshot) -> io::Result<()> {
    if !snap.segments.is_empty() {
        let doc = format_markdown_with_aliases(&snap.segments, &snap.meta, &snap.aliases);
        replace(&snap.dir, MARKDOWN, doc.as_bytes())?;
    }
    Ok(())
}

pub fn load(root: &Path, id: &str) -> io::Result<Snapshot> {
    read_snapshot(&directory(root, id)?, id)
}

fn read_snapshot(dir: &Path, id: &str) -> io::Result<Snapshot> {
    let data = Metadata::read(dir, id)?;
    let mut seen = HashSet::new();
    let mut segments = Vec::new();
    let mut damaged_lines = 0;
    let log = File::open(checked(dir.join(LOG))?)?;
    // Split bytes rather than UTF-8 lines. Even a torn multi-byte character at EOF must not
    // prevent recovering the rest. Read errors themselves always propagate, including at EOF.
    for bytes in BufReader::new(log).split(b'\n') {
        let bytes = bytes?;
        let Some(s) = serde_json::from_slice::<Line>(&bytes)
            .ok()
            .and_then(Line::segment)
        else {
            damaged_lines += 1;
            continue;
        };
        if seen.insert((s.source, s.id)) {
            segments.push(s);
        }
    }
    if segments.is_empty() && damaged_lines > 0 {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "no intact transcript lines",
        ));
    }
    segments.sort_by_key(|s| s.start);
    Ok(Snapshot {
        id: data.id,
        started_at_ms: data.started_at_ms,
        meta: MeetingMeta {
            title: data.title,
            date: data.date,
            engine: data.engine,
            language: data.language,
            summary: data.summary,
        },
        aliases: normalized(&data.aliases),
        segments,
        markdown_path: dir.join(MARKDOWN),
        damaged_lines,
        dir: dir.to_owned(),
    })
}

fn normalized(names: &Aliases) -> Aliases {
    names
        .iter()
        .filter_map(|(&id, name)| {
            let name = normalize_speaker_name(name);
            (!name.is_empty()).then_some((id, name))
        })
        .collect()
}

/// Older SQLite-only meetings have no journal and therefore no aliases.
pub fn aliases(root: &Path, id: &str) -> io::Result<Aliases> {
    match Metadata::read(&directory(root, id)?, id) {
        Ok(data) => Ok(normalized(&data.aliases)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Aliases::new()),
        Err(e) => Err(e),
    }
}

/// Resolve an existing export without loading the full transcript.
pub fn markdown_path(root: &Path, id: &str) -> io::Result<Option<PathBuf>> {
    let path = checked(directory(root, id)?.join(MARKDOWN))?;
    match fs::metadata(&path) {
        Ok(info) if info.is_file() => Ok(Some(path)),
        Ok(_) => Err(io::Error::new(
            ErrorKind::InvalidData,
            "invalid Markdown file",
        )),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// On the first edit of a SQLite-only meeting, publish a complete journal in one rename.
/// Nothing in the staging directory can be replayed over the source data after a crash.
pub fn rename_stored(
    root: &Path,
    note: &crate::Note,
    rows: &[crate::Segment],
    names: &Aliases,
) -> io::Result<Snapshot> {
    let dir = directory(root, &note.id)?;
    if rows.is_empty() || rows.len() as i64 != note.segment_count {
        return Err(io::Error::new(ErrorKind::InvalidData, "incomplete meeting"));
    }
    if dir.try_exists()? {
        return edit_speakers(&dir, &note.id, names, Some(rows.len()));
    }
    fs::create_dir_all(root)?;
    let staging = tempfile::tempdir_in(root)?;
    Metadata {
        id: note.id.clone(),
        started_at_ms: note.started_at_ms,
        title: Some(note.title.clone()),
        date: None,
        engine: note.engine.clone(),
        language: note.language.clone(),
        summary: note.summary.clone(),
        aliases: normalized(names),
    }
    .write(staging.path())?;
    let mut log = io::BufWriter::new(File::create_new(staging.path().join(LOG))?);
    for row in rows {
        let line = Line {
            id: u64::try_from(row.idx).map_err(io::Error::other)?,
            start_ms: u64::try_from(row.start_ms).map_err(io::Error::other)?,
            end_ms: u64::try_from(row.end_ms).map_err(io::Error::other)?,
            speaker: row
                .speaker
                .map(u32::try_from)
                .transpose()
                .map_err(io::Error::other)?,
            source: row.source.clone(),
            text: row.text.clone(),
            aux_text: None,
        };
        serde_json::to_writer(&mut log, &line)?;
        log.write_all(b"\n")?;
    }
    log.flush()?;
    log.get_ref().sync_all()?;
    drop(log);
    let mut snap = render(staging.path(), &note.id)?;
    if snap.segments.len() != rows.len() {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "invalid meeting rows",
        ));
    }
    fs::rename(staging.path(), &dir)?;
    sync_dir(root)?;
    snap.markdown_path = dir.join(MARKDOWN);
    snap.dir = dir;
    Ok(snap)
}

/// Edit the mapping for a completed meeting. If rendering fails the marker survives, so
/// recovery can regenerate the Markdown from the new names without rewriting any source text.
pub fn rename_speakers(root: &Path, id: &str, names: &Aliases) -> io::Result<Snapshot> {
    edit_speakers(&directory(root, id)?, id, names, None)
}

fn edit_speakers(
    dir: &Path,
    id: &str,
    names: &Aliases,
    expected_rows: Option<usize>,
) -> io::Result<Snapshot> {
    let mut snap = read_snapshot(dir, id)?;
    // Do this before creating .pending. A partial copy must never replace an intact
    // SQLite meeting during recovery from a failed edit.
    if snap.segments.is_empty() || expected_rows.is_some_and(|n| snap.segments.len() != n) {
        return Err(io::Error::new(ErrorKind::InvalidData, "incomplete journal"));
    }
    let _lock = marker(dir, true)?;
    let mut data = Metadata::read(dir, id)?;
    snap.aliases = normalized(names);
    data.aliases = snap.aliases.clone();
    data.write(dir)?;
    write_markdown(&snap)?;
    clear_marker(dir)?;
    Ok(snap)
}

/// Delete only Wisp's files. Never recursively remove a user-selected directory.
pub fn remove(root: &Path, id: &str) -> io::Result<()> {
    let dir = directory(root, id)?;
    match Metadata::read(&dir, id) {
        Ok(_) => (),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    }
    let lock = match marker(&dir, false) {
        Ok(lock) => Some(lock),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    minutes::remove_owned(&dir)?;
    for name in [PENDING, MARKDOWN, LOG, META] {
        match fs::remove_file(dir.join(name)) {
            Ok(()) => (),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
    }
    drop(lock);
    match fs::remove_dir(dir) {
        Err(e) if e.kind() == ErrorKind::DirectoryNotEmpty => Ok(()),
        result => result,
    }
}

fn directory(root: &Path, id: &str) -> io::Result<PathBuf> {
    let upper = id.to_ascii_uppercase();
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        || matches!(upper.as_str(), "NUL" | "CON" | "AUX" | "PRN")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.as_bytes()[3].is_ascii_digit())
    {
        return Err(io::Error::new(
            ErrorKind::InvalidInput,
            "invalid meeting ID",
        ));
    }
    checked(root.join(id))
}

fn checked(path: PathBuf) -> io::Result<PathBuf> {
    match fs::symlink_metadata(&path) {
        Ok(meta) => {
            #[cfg(windows)]
            let redirected = {
                use std::os::windows::fs::MetadataExt;
                meta.file_attributes() & 0x400 != 0 // FILE_ATTRIBUTE_REPARSE_POINT, including junctions
            };
            #[cfg(not(windows))]
            let redirected = meta.is_symlink();
            if redirected {
                return Err(io::Error::new(
                    ErrorKind::InvalidInput,
                    "redirected journal path",
                ));
            }
        }
        Err(e) if e.kind() == ErrorKind::NotFound => (),
        Err(e) => return Err(e),
    }
    Ok(path)
}

fn marker(dir: &Path, create: bool) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(create)
        .open(checked(dir.join(PENDING))?)?;
    file.try_lock()?;
    Ok(file)
}

fn clear_marker(dir: &Path) -> io::Result<()> {
    fs::remove_file(dir.join(PENDING))?;
    sync_dir(dir)
}

fn replace(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let mut tmp = NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(checked(dir.join(name))?)?;
    sync_dir(dir)
}

#[cfg(unix)]
fn sync_dir(dir: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;
    use wisp_core::{AudioSourceKind::*, SpeakerId};

    fn start(root: &Path) -> Journal {
        Journal::create(
            root,
            "meeting-01",
            123456,
            &MeetingMeta {
                title: Some("同步ミーティング".into()),
                language: Some("auto".into()),
                engine: Some("test".into()),
                ..Default::default()
            },
        )
        .unwrap()
    }

    fn line(id: u64, text: &str) -> TranscriptSegment {
        let mut s = TranscriptSegment::new(
            id,
            text,
            Duration::from_millis(245)..Duration::from_secs(1),
            System,
        );
        s.status = SegmentStatus::Final;
        s.speaker = Some(SpeakerId(0));
        s
    }

    #[test]
    fn minutes_use_latest_names_and_never_replace_transcript() {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        let id = "meeting-01";
        let mut db = crate::Library::open_in_memory().unwrap();
        db.save_note(id, &MeetingMeta::default(), 9000, &[line(0, "Hello")])
            .unwrap();
        let (note, rows) = db.get_note(id).unwrap().unwrap();
        let prepare = |rev| minutes::Draft::prepare(root, &note, &rows, rev);
        let publish = |draft: minutes::Draft, text: &str| {
            draft.publish(root, "local".into(), "model".into(), text)
        };

        assert!(minutes::read(root, id).unwrap().is_none());
        let draft = prepare(None).unwrap();
        assert!(draft.input.contains("Hello"));
        let dir = root.join(id);
        let transcript = fs::read(dir.join(MARKDOWN)).unwrap();
        let log = fs::read(dir.join(LOG)).unwrap();
        let first = publish(draft, "# Summary").unwrap();
        assert_eq!(first.path, dir.join("minutes.md"));
        assert_eq!(transcript, fs::read(dir.join(MARKDOWN)).unwrap());
        assert!(prepare(None).is_err());
        let again = || prepare(Some(first.revision.clone())).unwrap();
        assert!(publish(again(), " ").is_err());
        let in_progress = again();
        rename_speakers(root, id, &Aliases::from([(0, "小林".to_string())])).unwrap();
        assert!(publish(in_progress, "outdated").is_err());
        let saved = minutes::read(root, id).unwrap().unwrap();
        assert!(saved.stale);
        assert_eq!(saved.body, "# Summary");
        let renamed = fs::read(dir.join(MARKDOWN)).unwrap();
        let latest = again();
        assert!(latest.input.contains("小林"));
        assert!(!latest.input.contains("# Summary"));
        let second = publish(latest, "# 小林").unwrap();
        assert!(!minutes::read(root, id).unwrap().unwrap().stale);
        assert_eq!(fs::read(dir.join(MARKDOWN)).unwrap(), renamed);
        assert_eq!(fs::read(dir.join(LOG)).unwrap(), log);
        let last = prepare(Some(second.revision)).unwrap();
        remove(root, id).unwrap();
        assert!(!dir.exists());
        assert!(publish(last, "deleted").is_err());
        assert!(!dir.exists());
    }

    #[test]
    fn minutes_require_a_finished_meeting_and_protect_external_edits() {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        let id = "meeting-01";
        let mut j = start(root);
        let turn = line(0, "Hello");
        j.append(&turn).unwrap();
        let mut db = crate::Library::open_in_memory().unwrap();
        db.save_note(id, &MeetingMeta::default(), 9000, &[turn])
            .unwrap();
        let (note, rows) = db.get_note(id).unwrap().unwrap();
        let prepare = || minutes::Draft::prepare(root, &note, &rows, None);
        let snap = j.finish().unwrap();
        assert!(prepare().is_err());
        snap.mark_complete().unwrap();
        let draft = prepare().unwrap();
        let path = root.join(id).join("minutes.md");
        fs::write(&path, "personal notes").unwrap();
        assert!(draft
            .publish(root, "local".into(), "model".into(), "new")
            .is_err());
        assert!(prepare().is_err());
        remove(root, id).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "personal notes");
    }

    #[test]
    fn commit_before_stop_filter_and_order_across_streams() {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        let mut j = start(root);
        let mut s = line(0, "好的。\n明日の会議。");
        s.status = SegmentStatus::Partial;
        assert!(!j.append(&s).unwrap());
        assert!(!j.append(&line(0, " ")).unwrap());
        s.status = SegmentStatus::Final;
        assert!(j.append(&s).unwrap());
        assert!(!j.append(&s).unwrap());
        let data = fs::read_to_string(root.join(j.id()).join("transcript.jsonl")).unwrap();
        assert_eq!(data.lines().count(), 1);
        let row: serde_json::Value = serde_json::from_str(&data).unwrap();
        assert_eq!(row["source"], "system");
        assert_eq!(row["speaker"], 0);
        assert_eq!(row["text"], s.text);
        assert_eq!(row["start_ms"], 245);
        assert_eq!(row["end_ms"], 1000);
        assert_eq!(row["id"], 0);
        let mut mic = line(0, "My first words");
        mic.source = Microphone;
        mic.start = Duration::ZERO;
        mic.speaker = None;
        assert!(j.append(&mic).unwrap());
        let snap = j.finish().unwrap();
        assert_eq!(snap.segments, vec![mic, s]);
        let text = fs::read_to_string(&snap.markdown_path).unwrap();
        assert!(text.contains("同步ミーティング") && text.contains("[0:00]"));
        assert!(text.find("My first words").unwrap() < text.find("明日").unwrap());
        assert_eq!(pending(root).unwrap(), std::slice::from_ref(&snap.id));
        snap.mark_complete().unwrap();
        snap.mark_complete().unwrap();
        assert!(pending(root).unwrap().is_empty());
    }

    #[test]
    fn crash_recovery_preserves_corrupt_tail_and_replays_once() {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        let mut j = start(root);
        let id = j.id().to_owned();
        j.append(&line(1, "first")).unwrap();
        j.set_aliases(&Aliases::from([(0, "王先生".into())]))
            .unwrap();
        assert!(pending(root).unwrap().is_empty()); // another process cannot finalize us
        assert!(recover(root, &id).is_err());
        drop(j);
        let log = root.join(&id).join("transcript.jsonl");
        let mut bytes = fs::read(&log).unwrap();
        bytes.extend_from_within(..);
        bytes.extend_from_slice(b"{\"id\":2,\"text\":\"\xe6\x98");
        fs::write(&log, &bytes).unwrap();
        assert_eq!(pending(root).unwrap(), std::slice::from_ref(&id));
        let first = recover(root, &id).unwrap();
        assert_eq!(first.damaged_lines, 1);
        assert_eq!(first.started_at_ms, 123456);
        assert_eq!(first.segments.len(), 1);
        let md = fs::read_to_string(&first.markdown_path).unwrap();
        assert!(md.contains("王先生"));
        let second = recover(root, &id).unwrap();
        assert_eq!(fs::read_to_string(&second.markdown_path).unwrap(), md);
        assert_eq!(fs::read(&log).unwrap(), bytes);
        second.mark_complete().unwrap();
        assert!(pending(root).unwrap().is_empty());
    }

    #[test]
    fn speaker_edits_regenerate_only_owned_outputs() {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        let mut j = start(root);
        j.append(&line(0, "Hello")).unwrap();
        let snap = j.finish().unwrap();
        snap.mark_complete().unwrap();
        let dir = root.join(&snap.id);
        let log = dir.join("transcript.jsonl");
        let bytes = fs::read(&log).unwrap();
        let md = fs::read(&snap.markdown_path).unwrap();
        let names = Aliases::from([(0, "Alicia".to_string())]);
        rename_speakers(root, &snap.id, &names).unwrap();
        assert_eq!(aliases(root, &snap.id).unwrap(), names);
        assert!(fs::read_to_string(&snap.markdown_path)
            .unwrap()
            .contains("Alicia"));
        rename_speakers(root, &snap.id, &Aliases::new()).unwrap();
        assert_eq!(fs::read(&snap.markdown_path).unwrap(), md);
        assert_eq!(fs::read(&log).unwrap(), bytes);
        assert!(pending(root).unwrap().is_empty());
        fs::write(dir.join("notes.txt"), "mine").unwrap();
        remove(root, &snap.id).unwrap();
        assert!(!log.exists() && !snap.markdown_path.exists());
        assert_eq!(fs::read_to_string(dir.join("notes.txt")).unwrap(), "mine");
    }

    #[test]
    fn refuse_collisions_unsafe_ids_and_empty_exports() {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        for id in [
            "",
            "..",
            "../out",
            r"..\escape",
            "C:bad",
            "COM1",
            "/absolute",
            "x:y",
        ] {
            assert!(Journal::create(root, id, 0, &MeetingMeta::default()).is_err());
        }
        let j = start(root);
        assert!(Journal::create(root, j.id(), 0, &MeetingMeta::default()).is_err());
        assert!(!j.finish().unwrap().markdown_path.exists());
        assert!(pending(root).unwrap().is_empty());
    }

    #[test]
    fn failed_export_is_retryable() {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        let mut j = start(root);
        let id = j.id().to_owned();
        j.append(&line(1, "keep")).unwrap();
        let dest = root.join(&id).join("transcript.md");
        fs::create_dir(&dest).unwrap();
        assert!(j.finish().is_err());
        assert_eq!(pending(root).unwrap(), std::slice::from_ref(&id));
        fs::remove_dir(&dest).unwrap();
        let snap = recover(root, &id).unwrap();
        assert_eq!(snap.segments.len(), 1);
        assert!(dest.exists());
    }

    #[test]
    fn migrate_legacy_note_before_rename_without_indexing_an_incomplete_copy() {
        let root = tempdir().unwrap();
        let root = root.path();
        let mut db = crate::Library::open_in_memory().unwrap();
        let id = "legacy-note";
        db.save_note(
            id,
            &MeetingMeta::default(),
            9000,
            &[line(1, "first"), line(2, "second")],
        )
        .unwrap();
        let (note, mut rows) = db.get_note(id).unwrap().unwrap();
        assert!(markdown_path(root, id).unwrap().is_none());
        assert!(aliases(root, id).unwrap().is_empty());
        let names = Aliases::from([(0, "Kiko".to_string())]);
        rows[1].start_ms = -1;
        assert!(rename_stored(root, &note, &rows, &names).is_err());
        assert!(!root.join(id).exists());
        assert!(pending(root).unwrap().is_empty());
        rows[1].start_ms = 245;
        let snap = rename_stored(root, &note, &rows, &names).unwrap();
        assert_eq!(snap.segments.len(), 2);
        assert_eq!(snap.started_at_ms, 9000);
        assert_eq!(snap.aliases, names);
        assert_eq!(
            markdown_path(root, id).unwrap().unwrap(),
            snap.markdown_path
        );
        assert!(fs::read_to_string(&snap.markdown_path)
            .unwrap()
            .contains("Kiko"));
        let edited = rename_stored(root, &note, &rows, &Aliases::new()).unwrap();
        assert!(!fs::read_to_string(&edited.markdown_path)
            .unwrap()
            .contains("Kiko"));
        assert!(pending(root).unwrap().is_empty());
    }

    #[test]
    fn rename_never_publishes_a_truncated_copy_over_a_complete_meeting() {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        let mut db = crate::Library::open_in_memory().unwrap();
        let mut j = start(root);
        j.append(&line(0, "alpha")).unwrap();
        j.append(&line(1, "beta")).unwrap();
        let snap = j.finish().unwrap();
        crate::recorder::index(&mut db, &snap).unwrap();
        let (note, rows) = db.get_note(&snap.id).unwrap().unwrap();
        let log = snap.dir.join(LOG);
        let data = fs::read_to_string(&log).unwrap();
        fs::write(log, data.lines().next().unwrap()).unwrap();
        let names = Aliases::from([(0, "Alice".into())]);
        assert!(rename_stored(root, &note, &rows, &names).is_err());
        assert!(pending(root).unwrap().is_empty());
        assert!(aliases(root, &snap.id).unwrap().is_empty());
        assert!(fs::read_to_string(&snap.markdown_path)
            .unwrap()
            .contains("beta"));
    }

    #[test]
    fn malformed_marker_does_not_block_other_meetings() {
        let tmp = tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("invalid").join(PENDING)).unwrap();
        drop(start(root));
        assert_eq!(pending(root).unwrap(), ["meeting-01"]);
    }

    #[cfg(unix)]
    #[test]
    fn never_follow_a_redirected_meeting() {
        let tmp = tempdir().unwrap();
        let outside = tempdir().unwrap();
        let j = start(outside.path());
        let id = j.id().to_owned();
        drop(j);
        std::os::unix::fs::symlink(outside.path().join(&id), tmp.path().join(&id)).unwrap();
        assert!(pending(tmp.path()).unwrap().is_empty());
        assert!(recover(tmp.path(), &id).is_err());
        assert!(remove(tmp.path(), &id).is_err());
        assert!(outside.path().join(&id).join("metadata.json").exists());
    }
}
