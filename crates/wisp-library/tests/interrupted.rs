//! Exercise process death with the file lock held and no destructors run.
use std::process::Command;
use std::time::Duration;
use wisp_core::{AudioSourceKind, MeetingMeta, SegmentStatus, SpeakerId, TranscriptSegment};
use wisp_library::journal::{self, Aliases, Journal};
use wisp_library::recorder::{index, Recorder};
use wisp_library::Library;

#[test]
fn recover_after_process_exit() {
    const ENV: &str = "WISP_CRASH_TEST_CHILD_DIR";
    if let Some(path) = std::env::var_os(ENV) {
        let j = Journal::create(path.as_ref(), "interrupted", 42, &MeetingMeta::default()).unwrap();
        let writer = Recorder::start(j, |_| panic!("worker error")).unwrap();
        let mut line = TranscriptSegment::new(
            7,
            "次のリリースは金曜日です。",
            Duration::from_secs(1)..Duration::from_secs(5),
            AudioSourceKind::System,
        );
        line.status = SegmentStatus::Final;
        line.speaker = Some(SpeakerId(0));
        writer.append(line).unwrap();
        // This acknowledgement means the preceding final reached sync_data().
        writer
            .set_aliases(Aliases::from([(0, "林".into())]))
            .unwrap();
        std::process::exit(73);
    }

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "recover_after_process_exit"])
        .env(ENV, root)
        .status()
        .unwrap();
    assert_eq!(child.code(), Some(73));
    assert_eq!(journal::pending(root).unwrap(), ["interrupted"]);
    let snapshot = journal::recover(root, "interrupted").unwrap();
    let text = std::fs::read_to_string(&snapshot.markdown_path).unwrap();
    assert!(text.contains("[0:01] 林") && text.contains("金曜日"));
    let mut db = Library::open_in_memory().unwrap();
    // Simulate a second interruption after COMMIT but before clearing .pending.
    db.save_note(
        &snapshot.id,
        &snapshot.meta,
        snapshot.started_at_ms,
        &snapshot.segments,
    )
    .unwrap();
    index(&mut db, &journal::recover(root, "interrupted").unwrap()).unwrap();
    assert!(journal::pending(root).unwrap().is_empty());
    assert_eq!(db.list_notes().unwrap().len(), 1);
    assert_eq!(db.get_note("interrupted").unwrap().unwrap().1.len(), 1);
}
