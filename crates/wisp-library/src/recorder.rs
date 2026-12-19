//! Keep disk syncs off capture/recognition threads. A single writer orders both inputs.
use crate::journal::{Aliases, Journal, Snapshot};
use std::io;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use wisp_core::TranscriptSegment;

enum Entry {
    Final(TranscriptSegment),
    Rename(Aliases, Sender<io::Result<()>>),
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    /// The furthest timestamp actually synced across both sources.
    pub end_ms: u64,
    pub pending: usize,
}

pub struct Recorder {
    progress: Arc<Mutex<Progress>>,
    tx: Sender<Entry>,
    worker: JoinHandle<io::Result<Journal>>,
}

fn disconnected() -> io::Error {
    io::Error::other("meeting journal writer stopped unexpectedly")
}

impl Recorder {
    pub fn start(
        mut journal: Journal,
        failure: impl FnOnce(&io::Error) + Send + 'static,
    ) -> io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let progress = Arc::new(Mutex::new(Progress::default()));
        let acknowledged = progress.clone();
        let worker = thread::Builder::new()
            .name("meeting-journal".into())
            .spawn(move || {
                for entry in rx {
                    match entry {
                        Entry::Final(s) => {
                            let saved = match journal.append(&s) {
                                Ok(saved) => saved,
                                Err(e) => {
                                    failure(&e);
                                    return Err(e);
                                }
                            };
                            let mut p = acknowledged.lock().map_err(|_| disconnected())?;
                            p.pending -= 1;
                            if saved {
                                p.end_ms = p.end_ms.max(s.end.as_millis() as u64);
                            }
                        }
                        Entry::Rename(names, ack) => {
                            let _ = ack.send(journal.set_aliases(&names));
                        }
                    }
                }
                Ok(journal)
            })?;
        Ok(Self {
            tx,
            worker,
            progress,
        })
    }

    pub fn progress(&self) -> io::Result<Progress> {
        self.progress.lock().map(|p| *p).map_err(|_| disconnected())
    }

    pub fn append(&self, segment: TranscriptSegment) -> io::Result<()> {
        self.progress.lock().map_err(|_| disconnected())?.pending += 1;
        self.tx
            .send(Entry::Final(segment))
            .map_err(|_| disconnected())
    }

    pub fn set_aliases(&self, aliases: Aliases) -> io::Result<()> {
        let (ack, rx) = mpsc::channel();
        self.tx
            .send(Entry::Rename(aliases, ack))
            .map_err(|_| disconnected())?;
        rx.recv().map_err(|_| disconnected())?
    }

    /// Stop accepting new entries. Drain every queued final before reading the journal.
    pub fn finish(self) -> io::Result<Snapshot> {
        drop(self.tx);
        self.worker.join().map_err(|_| disconnected())??.finish()
    }
}

/// The marker is the last write. A crash during indexing can safely replay the same meeting ID.
pub fn index(db: &mut crate::Library, snapshot: &Snapshot) -> io::Result<()> {
    if !snapshot.segments.is_empty() {
        db.save_note(
            &snapshot.id,
            &snapshot.meta,
            snapshot.started_at_ms,
            &snapshot.segments,
        )
        .map_err(io::Error::other)?;
    }
    snapshot.mark_complete()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{journal, Library};
    use std::time::Duration;
    use wisp_core::{export::MeetingMeta, AudioSourceKind, SegmentStatus, SpeakerId};

    #[test]
    fn flushes_queued_finals_and_names_before_indexing() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let journal = Journal::create(root, "queue", 111, &MeetingMeta::default()).unwrap();
        let rec = Recorder::start(journal, |_| {}).unwrap();
        let mut s = TranscriptSegment::new(
            0,
            "確認",
            Duration::ZERO..Duration::from_secs(1),
            AudioSourceKind::System,
        );
        s.status = SegmentStatus::Final;
        s.speaker = Some(SpeakerId(0));
        rec.append(s.clone()).unwrap();
        rec.set_aliases(Aliases::from([(0, "Alice".to_owned())]))
            .unwrap();
        let progress = rec.progress().unwrap();
        assert_eq!((progress.pending, progress.end_ms), (0, 1000));
        s.id = 1;
        s.text = "最后一句".into();
        rec.append(s).unwrap();
        let snap = rec.finish().unwrap();
        assert_eq!(snap.segments.len(), 2);
        assert!(std::fs::read_to_string(&snap.markdown_path)
            .unwrap()
            .contains("Alice"));
        assert_eq!(journal::pending(root).unwrap(), ["queue"]);
        let mut db = Library::open(root.join("library.db")).unwrap();
        index(&mut db, &snap).unwrap();
        assert!(journal::pending(root).unwrap().is_empty());
        assert_eq!(db.get_note("queue").unwrap().unwrap().1[1].text, "最后一句");
    }
}
