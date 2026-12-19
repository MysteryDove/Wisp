//! Transcript export to common text/subtitle formats.
//!
//! Pure formatting over [`TranscriptSegment`]s, so it's fully unit-tested and reused by any shell
//! (the desktop app today, a CLI later).

use std::collections::BTreeMap;
use std::time::Duration;

use crate::transcript::{AudioSourceKind, SpeakerId, TranscriptSegment};

/// A transcript export format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExportFormat {
    /// Plain text — segments merged into paragraphs, no timestamps.
    Txt,
    /// SubRip subtitles (numbered cues, `HH:MM:SS,mmm` timestamps).
    Srt,
    /// WebVTT subtitles (`WEBVTT` header, `HH:MM:SS.mmm` timestamps).
    Vtt,
    /// Structured Markdown — a meeting document: YAML front-matter, optional summary, then a diarized,
    /// timestamped, speaker-labelled transcript. Human- *and* agent-readable.
    Markdown,
}

impl ExportFormat {
    /// Parses a format from its name/extension (case-insensitive): `txt`/`text`, `srt`, `vtt`, `md`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.to_ascii_lowercase().as_str() {
            "txt" | "text" => Some(Self::Txt),
            "srt" => Some(Self::Srt),
            "vtt" => Some(Self::Vtt),
            "md" | "markdown" => Some(Self::Markdown),
            _ => None,
        }
    }

    /// The file extension for this format.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Txt => "txt",
            Self::Srt => "srt",
            Self::Vtt => "vtt",
            Self::Markdown => "md",
        }
    }
}

/// Renders `segments` into `format` as a single string. Empty/whitespace-only segments are skipped.
/// Markdown uses empty [`MeetingMeta`]; call [`format_markdown`] directly to pass meeting metadata.
pub fn format_transcript(segments: &[TranscriptSegment], format: ExportFormat) -> String {
    match format {
        ExportFormat::Txt => format_txt(segments),
        ExportFormat::Srt => format_srt(segments),
        ExportFormat::Vtt => format_vtt(segments),
        ExportFormat::Markdown => format_markdown(segments, &MeetingMeta::default()),
    }
}

/// A run of consecutive segments merged into one readable block — what the UI shows as a line and
/// what plain-text export emits as a paragraph. Subtitles (SRT/VTT) keep the original fine segments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paragraph {
    pub start: Duration,
    pub end: Duration,
    pub speaker: Option<SpeakerId>,
    /// Which stream this block came from — so a meeting export can label it Me / Them.
    pub source: AudioSourceKind,
    pub text: String,
}

/// Longest silence kept inside one paragraph; a longer pause starts a new paragraph.
pub const PARAGRAPH_GAP: Duration = Duration::from_millis(1500);

/// Soft cap on a paragraph's length in characters; the next segment then starts a fresh paragraph.
const MAX_PARAGRAPH_CHARS: usize = 240;

/// Merges consecutive segments into paragraphs, breaking on a speaker change, a pause longer than
/// [`PARAGRAPH_GAP`], or once a paragraph passes [`MAX_PARAGRAPH_CHARS`]. Blank segments are skipped.
/// Engines (and our windowing) emit one segment per utterance, which reads as a wall of short lines;
/// grouping turns that into document-like paragraphs without touching the fine SRT/VTT cues.
pub fn group_paragraphs(segments: &[TranscriptSegment]) -> Vec<Paragraph> {
    group_turns(segments, false)
}

fn group_turns(segments: &[TranscriptSegment], single_local_voice: bool) -> Vec<Paragraph> {
    let mut paragraphs: Vec<Paragraph> = Vec::new();

    for segment in segments {
        let text = segment.text.trim();
        if text.is_empty() {
            continue;
        }

        let speaker = if single_local_voice && segment.source == AudioSourceKind::Microphone {
            None
        } else {
            segment.speaker
        };
        match paragraphs.last_mut() {
            Some(para) if continues(para, segment, speaker) => {
                para.text = join_text(&para.text, text);
                para.end = segment.end;
            }
            _ => paragraphs.push(Paragraph {
                start: segment.start,
                end: segment.end,
                speaker,
                source: segment.source,
                text: text.to_owned(),
            }),
        }
    }

    paragraphs
}

/// Whether `segment` continues `para`: same stream and speaker, a short-enough pause, and still under
/// the cap. The source check keeps a meeting's Me / Them turns in separate blocks.
fn continues(para: &Paragraph, segment: &TranscriptSegment, speaker: Option<SpeakerId>) -> bool {
    para.source == segment.source
        && para.speaker == speaker
        && segment.start.saturating_sub(para.end) <= PARAGRAPH_GAP
        && para.text.chars().count() < MAX_PARAGRAPH_CHARS
}

/// Joins `next` onto `prev`, inserting a space only when `next` opens with an ASCII word character —
/// so spaced scripts stay readable while CJK runs together.
fn join_text(prev: &str, next: &str) -> String {
    if next
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric())
    {
        format!("{prev} {next}")
    } else {
        format!("{prev}{next}")
    }
}

/// Plain text: one paragraph per block (speaker-labelled when diarized), a blank line between blocks.
fn format_txt(segments: &[TranscriptSegment]) -> String {
    let mut out: String = group_paragraphs(segments)
        .iter()
        .map(labelled_paragraph)
        .collect::<Vec<_>>()
        .join("\n\n");
    if !out.is_empty() {
        out.push('\n');
    }
    out
}

/// A paragraph's text, prefixed with its speaker (`Speaker 1: …`) when diarization labelled it.
fn labelled_paragraph(para: &Paragraph) -> String {
    match para.speaker {
        Some(speaker) => format!("{}: {}", speaker_label(speaker), para.text),
        None => para.text.clone(),
    }
}

/// App-supplied context for a Markdown meeting export — the bits the pure formatter can't derive from
/// the segments (the shell knows the date, model, and any AI summary). Duration and the participant
/// list ARE derived from the segments here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MeetingMeta {
    /// Document title; defaults to "Meeting transcript" when absent.
    pub title: Option<String>,
    /// ISO date/time string, formatted by the shell (so core needs no clock/date dependency).
    pub date: Option<String>,
    /// The transcription model/engine used.
    pub engine: Option<String>,
    /// The transcription language.
    pub language: Option<String>,
    /// An AI-generated summary to lead the document with, when one is available.
    pub summary: Option<String>,
}

/// Renders a structured Markdown meeting document: YAML front-matter (title, date, duration,
/// participants, engine, language), an optional `## Summary`, then a `## Transcript` of diarized,
/// timestamped, Me/Them-labelled paragraphs — human-readable and clean for an LLM/agent to consume.
pub fn format_markdown(segments: &[TranscriptSegment], meta: &MeetingMeta) -> String {
    render_markdown(segments, meta, None)
}

/// Uses the same per-meeting labels as the live view. Raw IDs are never renumbered on export.
pub fn format_markdown_with_aliases(
    segments: &[TranscriptSegment],
    meta: &MeetingMeta,
    aliases: &BTreeMap<u32, String>,
) -> String {
    render_markdown(segments, meta, Some(aliases))
}

/// Mirrors normalizeSpeakerName in app/src/lib/speakers.ts. Single-line names only, including
/// when a journal was edited outside Wisp. An empty result resets this speaker's display name.
pub fn normalize_speaker_name(name: &str) -> String {
    let mut label = String::new();
    let mut length = 0;
    for ch in name.chars() {
        if ch.is_control()
            || ch.is_whitespace()
            || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        {
            if label.is_empty() || label.ends_with(' ') {
                continue;
            }
            label.push(' ');
        } else {
            label.push(ch);
        }
        length += 1;
        if length == 64 {
            break;
        }
    }
    if label.ends_with(' ') {
        label.pop();
    }
    label
}

// YAML and Markdown need different escapes. Keep the participants array as plain names, and
// avoid a name closing the bold label or introducing a link/HTML in the rendered transcript.
fn markdown_name(name: &str) -> String {
    let mut escaped = String::new();
    for ch in name.chars() {
        if matches!(
            ch,
            '\\' | '*' | '_' | '[' | ']' | '`' | '<' | '>' | '&' | '~' | '|'
        ) {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

fn render_markdown(
    segments: &[TranscriptSegment],
    meta: &MeetingMeta,
    aliases: Option<&BTreeMap<u32, String>>,
) -> String {
    // Older dual-input captures can contain overlapping mic and system speaker IDs.
    // Reserve IDs for the system in that case, but keep all voices for an in-room mic.
    let single_local_voice =
        aliases.is_some() && segments.iter().any(|s| s.source == AudioSourceKind::System);
    let paragraphs = group_turns(segments, single_local_voice);

    let mut out = front_matter(&paragraphs, meta, aliases);

    out.push_str(&format!(
        "# {}\n\n",
        meta.title.as_deref().unwrap_or("Meeting transcript")
    ));

    if let Some(summary) = meta
        .summary
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        out.push_str("## Summary\n\n");
        out.push_str(summary);
        out.push_str("\n\n");
    }

    out.push_str("## Transcript\n\n");
    for para in &paragraphs {
        let stamp = short_timestamp(para.start);
        match meeting_label(para, aliases) {
            Some(who) => out.push_str(&format!(
                "**[{stamp}] {}:** {}\n\n",
                markdown_name(&who),
                para.text
            )),
            None => out.push_str(&format!("**[{stamp}]** {}\n\n", para.text)),
        }
    }

    out
}

/// The YAML front-matter block — only the fields present/derivable, so a bare file export stays minimal
/// while a full meeting carries its context.
fn front_matter(
    paragraphs: &[Paragraph],
    meta: &MeetingMeta,
    aliases: Option<&BTreeMap<u32, String>>,
) -> String {
    let mut lines: Vec<String> = Vec::new();

    lines.push(format!(
        "title: {}",
        yaml_scalar(meta.title.as_deref().unwrap_or("Meeting transcript"))
    ));
    if let Some(date) = meta.date.as_deref() {
        lines.push(format!("date: {}", yaml_scalar(date)));
    }
    if let Some(duration) = paragraphs.iter().map(|p| p.end).max() {
        lines.push(format!("duration: {}", full_timestamp(duration)));
    }

    let participants = participants(paragraphs, aliases);
    if !participants.is_empty() {
        let joined = participants
            .iter()
            .map(|p| yaml_scalar(p))
            .collect::<Vec<_>>()
            .join(", ");
        lines.push(format!("participants: [{joined}]"));
    }
    if let Some(engine) = meta.engine.as_deref() {
        lines.push(format!("engine: {}", yaml_scalar(engine)));
    }
    if let Some(language) = meta.language.as_deref() {
        lines.push(format!("language: {}", yaml_scalar(language)));
    }

    format!("---\n{}\n---\n\n", lines.join("\n"))
}

/// The distinct speaker labels in first-seen order — the meeting's participant list.
fn participants(paragraphs: &[Paragraph], aliases: Option<&BTreeMap<u32, String>>) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for para in paragraphs {
        if let Some(label) = meeting_label(para, aliases) {
            if !seen.contains(&label) {
                seen.push(label);
            }
        }
    }
    seen
}

/// A, B, ... Z, AA, AB, ... Mirrors speakerLetter in app/src/lib/speakers.ts.
fn speaker_letter(mut id: u32) -> String {
    let mut label = String::new();
    loop {
        label.insert(0, char::from(b'A' + (id % 26) as u8));
        if id < 26 {
            return label;
        }
        id = id / 26 - 1;
    }
}

/// Diarized room mics and remote voices share the same display rules.
/// Keep the old numeric labels for callers which have not opted into meeting aliases.
fn meeting_label(para: &Paragraph, aliases: Option<&BTreeMap<u32, String>>) -> Option<String> {
    if let (Some(names), Some(SpeakerId(id))) = (aliases, para.speaker) {
        return Some(
            names
                .get(&id)
                .map(|name| normalize_speaker_name(name))
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| speaker_letter(id)),
        );
    }
    match para.source {
        AudioSourceKind::Microphone => Some("Me".to_owned()),
        AudioSourceKind::System => Some(match para.speaker {
            Some(speaker) => format!("Them ({})", speaker_label(speaker)),
            None => "Them".to_owned(),
        }),
        _ => para.speaker.map(speaker_label),
    }
}

/// Escapes a string as a double-quoted YAML scalar, so a colon/bracket in a title or model name can't
/// break the front-matter.
fn yaml_scalar(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// `H:MM:SS` when there's an hour, else `M:SS` — a compact inline timestamp for the transcript.
fn short_timestamp(d: Duration) -> String {
    let secs = d.as_secs();
    let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// `HH:MM:SS` — the meeting's total length, for the front-matter.
fn full_timestamp(d: Duration) -> String {
    let secs = d.as_secs();
    format!(
        "{:02}:{:02}:{:02}",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

fn format_srt(segments: &[TranscriptSegment]) -> String {
    let mut out = String::new();
    let mut index = 1;
    for segment in segments {
        let text = segment.text.trim();
        if text.is_empty() {
            continue;
        }
        out.push_str(&format!(
            "{index}\n{} --> {}\n{}\n\n",
            timestamp(segment.start, ','),
            timestamp(segment.end, ','),
            labelled_text(segment),
        ));
        index += 1;
    }
    out
}

fn format_vtt(segments: &[TranscriptSegment]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for segment in segments {
        let text = segment.text.trim();
        if text.is_empty() {
            continue;
        }
        out.push_str(&format!(
            "{} --> {}\n{}\n\n",
            timestamp(segment.start, '.'),
            timestamp(segment.end, '.'),
            vtt_cue_body(segment),
        ));
    }
    out
}

/// VTT cue body: when the segment carries word-level timings, emit them as WebVTT inline timestamps
/// (`<00:00:00.500>word`) for karaoke-style highlighting; otherwise the plain labelled text. The
/// speaker label, if any, still prefixes the cue.
fn vtt_cue_body(segment: &TranscriptSegment) -> String {
    if segment.words.is_empty() {
        return labelled_text(segment);
    }

    let mut timed = String::new();
    for (i, word) in segment.words.iter().enumerate() {
        // The first word follows the cue's own start time, so drop its leading space.
        let text = if i == 0 {
            word.text.trim_start()
        } else {
            word.text.as_str()
        };
        timed.push_str(&format!("<{}>{text}", timestamp(word.start, '.')));
    }

    match segment.speaker {
        Some(speaker) => format!("{}: {timed}", speaker_label(speaker)),
        None => timed,
    }
}

/// Segment text, prefixed with its speaker (`Speaker 1: …`) once diarization has labelled it; the
/// raw text otherwise. Assumes the caller already skipped blank segments.
fn labelled_text(segment: &TranscriptSegment) -> String {
    let text = segment.text.trim();
    match segment.speaker {
        Some(speaker) => format!("{}: {text}", speaker_label(speaker)),
        None => text.to_owned(),
    }
}

/// Human label for a speaker, 1-based so `SpeakerId(0)` reads as `Speaker 1`.
fn speaker_label(id: SpeakerId) -> String {
    format!("Speaker {}", id.0 + 1)
}

/// `HH:MM:SS<sep>mmm` — `sep` is `,` for SRT and `.` for VTT.
fn timestamp(d: Duration, sep: char) -> String {
    let ms = d.as_millis();
    let hours = ms / 3_600_000;
    let minutes = (ms % 3_600_000) / 60_000;
    let seconds = (ms % 60_000) / 1_000;
    let millis = ms % 1_000;
    format!("{hours:02}:{minutes:02}:{seconds:02}{sep}{millis:03}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transcript::{AudioSourceKind, Word};

    fn seg(text: &str, start_ms: u64, end_ms: u64) -> TranscriptSegment {
        TranscriptSegment::new(
            0,
            text,
            Duration::from_millis(start_ms)..Duration::from_millis(end_ms),
            AudioSourceKind::File,
        )
    }

    #[test]
    fn from_name_parses_known_formats() {
        assert_eq!(ExportFormat::from_name("TXT"), Some(ExportFormat::Txt));
        assert_eq!(ExportFormat::from_name("srt"), Some(ExportFormat::Srt));
        assert_eq!(ExportFormat::from_name("vtt"), Some(ExportFormat::Vtt));
        assert_eq!(ExportFormat::from_name("md"), Some(ExportFormat::Markdown));
        assert_eq!(
            ExportFormat::from_name("Markdown"),
            Some(ExportFormat::Markdown)
        );
        assert_eq!(ExportFormat::Markdown.extension(), "md");
        assert_eq!(ExportFormat::from_name("docx"), None);
    }

    /// A segment from a specific stream (mic / system / file), for the Me-Them meeting-label tests.
    fn seg_src(
        text: &str,
        start_ms: u64,
        end_ms: u64,
        source: AudioSourceKind,
    ) -> TranscriptSegment {
        TranscriptSegment::new(
            0,
            text,
            Duration::from_millis(start_ms)..Duration::from_millis(end_ms),
            source,
        )
    }

    #[test]
    fn markdown_has_front_matter_summary_and_a_transcript() {
        let segs = vec![seg("hello there", 0, 2_000)];
        let meta = MeetingMeta {
            title: Some("Standup".to_owned()),
            date: Some("2026-06-04".to_owned()),
            engine: Some("Apple on-device speech".to_owned()),
            language: Some("en".to_owned()),
            summary: Some("Quick sync.".to_owned()),
        };
        let md = format_markdown(&segs, &meta);

        assert!(md.starts_with("---\n"), "opens with YAML front-matter");
        assert!(md.contains("title: \"Standup\""));
        assert!(md.contains("date: \"2026-06-04\""));
        assert!(md.contains("duration: 00:00:02"));
        assert!(md.contains("engine: \"Apple on-device speech\""));
        assert!(md.contains("# Standup"));
        assert!(md.contains("## Summary\n\nQuick sync.\n\n"));
        assert!(md.contains("## Transcript\n\n**[0:00]** hello there\n\n"));
    }

    #[test]
    fn markdown_labels_me_and_them_by_source() {
        let segs = vec![
            seg_src("morning", 0, 1_000, AudioSourceKind::Microphone),
            seg_src("hi back", 2_000, 3_000, AudioSourceKind::System),
        ];
        let md = format_markdown(&segs, &MeetingMeta::default());

        assert!(md.contains("participants: [\"Me\", \"Them\"]"));
        assert!(md.contains("**[0:00] Me:** morning"));
        assert!(md.contains("**[0:02] Them:** hi back"));
    }

    #[test]
    fn markdown_tags_the_diarized_far_end_speaker() {
        let mut s = seg_src("over here", 0, 1_000, AudioSourceKind::System);
        s.speaker = Some(SpeakerId(1));
        let md = format_markdown(&[s], &MeetingMeta::default());
        // System + a diarized speaker → "Them (Speaker 2)" (SpeakerId is 0-based, label 1-based).
        assert!(
            md.contains("**[0:00] Them (Speaker 2):** over here"),
            "{md}"
        );
    }

    #[test]
    fn meeting_aliases_label_each_turn_and_participants_without_mutating_ids() {
        let mut a = seg_src("開会します", 0, 900, AudioSourceKind::System);
        a.speaker = Some(SpeakerId(0));
        let mut mic = seg_src("收到", 1_000, 1_500, AudioSourceKind::Microphone);
        mic.speaker = Some(SpeakerId(0));
        let mut b = seg_src("Here", 2_000, 2_900, AudioSourceKind::System);
        b.speaker = Some(SpeakerId(1));
        let unknown = seg_src("Hello", 6_000, 6_300, AudioSourceKind::System);
        let mut again = a.clone();
        again.start = Duration::from_secs(4);
        again.end = Duration::from_secs(5);
        let segments = [a, mic, b, again, unknown];
        let aliases = std::collections::BTreeMap::from([
            (0, "  佐藤  ".to_string()),
            (1, " \t ".to_string()),
            (2, "Unused".to_string()),
        ]);
        let md = format_markdown_with_aliases(&segments, &MeetingMeta::default(), &aliases);
        assert!(
            md.contains("participants: [\"佐藤\", \"Me\", \"B\", \"Them\"]"),
            "{md}"
        );
        assert!(md.contains("**[0:00] 佐藤:** 開会します"));
        assert!(md.contains("**[0:04] 佐藤:** 開会します"));
        assert!(md.contains("**[0:01] Me:** 收到"));
        assert!(md.contains("**[0:02] B:** Here"));
        assert!(md.contains("**[0:06] Them:** Hello"));
        assert_eq!(segments[0].speaker, Some(SpeakerId(0)));
    }

    #[test]
    fn room_mic_only_identifies_each_speaker_but_legacy_dual_input_keeps_one_local_voice() {
        let mut a = seg_src("hello", 0, 900, AudioSourceKind::Microphone);
        a.speaker = Some(SpeakerId(0));
        let mut b = seg_src("there", 1_000, 1_500, AudioSourceKind::Microphone);
        b.speaker = Some(SpeakerId(1));
        let unassigned = seg_src("welcome", 2_000, 2_500, AudioSourceKind::Microphone);
        let mut segments = vec![a, b, unassigned];
        let names = BTreeMap::from([(0, "阿信".to_owned())]);
        let meta = MeetingMeta::default();
        let room = format_markdown_with_aliases(&segments, &meta, &names);
        assert!(
            room.contains("participants: [\"阿信\", \"B\", \"Me\"]"),
            "{room}"
        );
        assert!(room.contains("**[0:00] 阿信:** hello"));
        assert!(room.contains("**[0:01] B:** there"));
        assert!(room.contains("**[0:02] Me:** welcome"));

        let mut system = seg_src("yes", 3_000, 3_500, AudioSourceKind::System);
        system.speaker = Some(SpeakerId(0));
        segments.push(system);
        let dual = format_markdown_with_aliases(&segments, &meta, &names);
        assert!(dual.contains("participants: [\"Me\", \"阿信\"]"), "{dual}");
        assert!(dual.contains("**[0:00] Me:** hello there welcome"));
        assert!(dual.contains("**[0:03] 阿信:** yes"));
        assert_eq!(segments[0].speaker, Some(SpeakerId(0)));
    }

    #[test]
    fn unassigned_aliases_extend_past_z_and_remain_stable_in_reordered_transcripts() {
        let segments = [
            seg_with_speaker("first", 0, 100, 26),
            seg_with_speaker("second", 200, 300, 25),
            seg_with_speaker("third", 400, 500, 0),
        ];
        let md =
            format_markdown_with_aliases(&segments, &MeetingMeta::default(), &Default::default());
        assert!(md.contains("participants: [\"AA\", \"Z\", \"A\"]"), "{md}");
    }

    #[test]
    fn meeting_names_are_bounded_single_line_plain_text() {
        assert_eq!(
            normalize_speaker_name("   山田\t太郎 \r\n\u{202e}abc  "),
            "山田 太郎 abc"
        );
        assert_eq!(normalize_speaker_name(&"声".repeat(100)), "声".repeat(64));
        let names = std::collections::BTreeMap::from([(0, "Jin \"T\" <tag>**\n# Hi".to_owned())]);
        let segments = [seg_with_speaker("test", 0, 100, 0)];
        let md = format_markdown_with_aliases(&segments, &MeetingMeta::default(), &names);
        assert!(md.contains("participants: [\"Jin \\\"T\\\" <tag>** # Hi\"]"));
        assert!(
            md.contains("Jin \"T\" \\<tag\\>\\*\\* # Hi:** test"),
            "{md}"
        );
    }

    #[test]
    fn a_meeting_keeps_me_and_them_in_separate_blocks() {
        // Same speaker (None) but different streams must not merge into one paragraph.
        let segs = vec![
            seg_src("a", 0, 500, AudioSourceKind::Microphone),
            seg_src("b", 600, 1_000, AudioSourceKind::System),
        ];
        assert_eq!(group_paragraphs(&segs).len(), 2);
    }

    #[test]
    fn txt_merges_segments_into_a_paragraph_skipping_blanks() {
        let segs = vec![
            seg("hello", 0, 1000),
            seg("   ", 1000, 2000),
            seg("world", 2000, 3000),
        ];
        // Blank skipped; the two within PARAGRAPH_GAP merge into one paragraph (space before ASCII).
        assert_eq!(format_transcript(&segs, ExportFormat::Txt), "hello world\n");
    }

    #[test]
    fn srt_has_numbered_cues_and_comma_timestamps() {
        let segs = vec![seg("hi", 0, 2_500), seg("there", 3_000, 4_200)];
        let srt = format_transcript(&segs, ExportFormat::Srt);
        assert_eq!(
            srt,
            "1\n00:00:00,000 --> 00:00:02,500\nhi\n\n\
             2\n00:00:03,000 --> 00:00:04,200\nthere\n\n"
        );
    }

    #[test]
    fn vtt_has_header_and_dot_timestamps() {
        let segs = vec![seg("hi", 60_000, 61_000)];
        let vtt = format_transcript(&segs, ExportFormat::Vtt);
        assert_eq!(vtt, "WEBVTT\n\n00:01:00.000 --> 00:01:01.000\nhi\n\n");
    }

    fn seg_with_speaker(text: &str, start_ms: u64, end_ms: u64, speaker: u32) -> TranscriptSegment {
        let mut s = seg(text, start_ms, end_ms);
        s.speaker = Some(SpeakerId(speaker));
        s
    }

    #[test]
    fn prefixes_speaker_label_when_diarized() {
        // SpeakerId is 0-based; the label is 1-based.
        let segs = vec![
            seg_with_speaker("hello", 0, 1_000, 0),
            seg_with_speaker("hi back", 1_000, 2_000, 1),
        ];
        assert_eq!(
            format_transcript(&segs, ExportFormat::Txt),
            "Speaker 1: hello\n\nSpeaker 2: hi back\n"
        );
        assert_eq!(
            format_transcript(&segs, ExportFormat::Vtt),
            "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nSpeaker 1: hello\n\n\
             00:00:01.000 --> 00:00:02.000\nSpeaker 2: hi back\n\n"
        );
    }

    #[test]
    fn vtt_emits_word_level_timestamps_when_present() {
        let mut s = seg("Hello world", 0, 1_000);
        s.words = vec![
            Word {
                text: " Hello".into(),
                start: Duration::from_millis(0),
                end: Duration::from_millis(400),
            },
            Word {
                text: " world".into(),
                start: Duration::from_millis(500),
                end: Duration::from_millis(1_000),
            },
        ];
        assert_eq!(
            format_transcript(&[s], ExportFormat::Vtt),
            "WEBVTT\n\n00:00:00.000 --> 00:00:01.000\n\
             <00:00:00.000>Hello<00:00:00.500> world\n\n"
        );
    }

    #[test]
    fn word_timestamps_keep_the_speaker_prefix() {
        let mut s = seg_with_speaker("Hi", 0, 500, 0);
        s.words = vec![Word {
            text: "Hi".into(),
            start: Duration::from_millis(0),
            end: Duration::from_millis(500),
        }];
        let vtt = format_transcript(&[s], ExportFormat::Vtt);
        assert!(vtt.contains("Speaker 1: <00:00:00.000>Hi"));
    }

    #[test]
    fn empty_segments_produce_minimal_output() {
        assert_eq!(format_transcript(&[], ExportFormat::Txt), "");
        assert_eq!(format_transcript(&[], ExportFormat::Srt), "");
        assert_eq!(format_transcript(&[], ExportFormat::Vtt), "WEBVTT\n\n");
    }

    #[test]
    fn paragraphs_break_on_long_pause_and_speaker_change() {
        // Same speaker, short gap → one paragraph.
        assert_eq!(
            group_paragraphs(&[seg("a", 0, 500), seg("b", 800, 1200)]).len(),
            1
        );
        // A pause longer than PARAGRAPH_GAP → two paragraphs.
        assert_eq!(
            group_paragraphs(&[seg("a", 0, 500), seg("b", 3000, 3500)]).len(),
            2
        );
        // A speaker change splits even across a short gap.
        let spk = group_paragraphs(&[
            seg_with_speaker("a", 0, 500, 0),
            seg_with_speaker("b", 600, 1000, 1),
        ]);
        assert_eq!(spk.len(), 2);
    }

    #[test]
    fn cjk_segments_join_without_spaces() {
        let p = group_paragraphs(&[seg("你好", 0, 500), seg("世界", 700, 1200)]);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].text, "你好世界");
    }
}
