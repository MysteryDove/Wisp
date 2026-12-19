//! OpenRouter STT uses OpenAI-style multipart uploads. Speaker IDs are request-local:
//! only a whole-file request may return them. Live uses Wisp's own speaker tracker.
//! https://openrouter.ai/docs/guides/overview/multimodal/stt

use std::ops::Range;
use std::time::Duration;

use serde_json::Value;

use super::{
    body_or_error, diarized_segment, encode_wav_16bit, multipart_with_fields, to_result,
    CloudEngine, Result, TranscriptionResult, WispError,
};

impl CloudEngine {
    pub(super) fn transcribe_openrouter(
        &self,
        audio: &[f32],
        sample_rate: u32,
        file: bool,
    ) -> Result<TranscriptionResult> {
        check_size(audio.len())?;
        let diarize = file && self.router_diarizes;
        let wav = encode_wav_16bit(audio, sample_rate);
        let (content_type, body) = multipart(&wav, &self.model, &self.language, diarize);

        // A retried billable request can be charged twice. Bound the live wait separately
        // so a provider outage doesn't hold the VAD queue for minutes per utterance.
        let sent = ureq::post(&format!("{}/audio/transcriptions", self.base_url))
            .set(&self.auth_header, &self.auth_value)
            .set("Content-Type", &content_type)
            .timeout(Duration::from_secs(if file { 300 } else { 20 }))
            .send_bytes(&body);
        let response = body_or_error(sent)?;
        parse(&response, audio, sample_rate, diarize)
    }
}

fn check_size(samples: usize) -> Result<()> {
    // Reserve space for the WAV header and multipart fields before allocating PCM buffers.
    if samples > (25_000_000 - 4096) / 2 {
        return Err(WispError::Engine(
            "OpenRouter has a 25 MB WAV upload limit. Speaker IDs cannot be joined across requests. For longer files, use Qwen with local speaker detection or a local model.".into(),
        ));
    }
    Ok(())
}

pub(super) fn multipart(
    wav: &[u8],
    model: &str,
    language: &str,
    diarize: bool,
) -> (String, Vec<u8>) {
    let mut fields = vec![(
        "response_format",
        if diarize { "verbose_json" } else { "json" },
    )];
    // Use the STT API's normalized multipart parameter. It implicitly requests
    // word timing. Fish embeds labels in the text and rejects diarize.
    if diarize && model != "fish-audio/transcribe-1-pro" {
        fields.push(("diarize", "true"));
    }
    multipart_with_fields(wav, model, language, &fields)
}

fn parse(
    json: &str,
    audio: &[f32],
    sample_rate: u32,
    diarize: bool,
) -> Result<TranscriptionResult> {
    let response: Value = serde_json::from_str(json).map_err(|e| {
        WispError::Engine(format!("Invalid OpenRouter transcription response: {e}"))
    })?;
    let text = response["text"]
        .as_str()
        .ok_or_else(|| WispError::Engine("OpenRouter returned no transcription text".into()))?;
    let inline = fish_turns(text);
    if !inline.is_empty() && !diarize {
        let plain = inline
            .iter()
            .map(|(_, part)| *part)
            .collect::<Vec<_>>()
            .join(" ");
        return Ok(to_result(&plain, audio, sample_rate));
    }
    if diarize {
        let duration = audio.len() as f64 / sample_rate.max(1) as f64;
        let words = response["words"].as_array().map_or(&[][..], Vec::as_slice);
        let turns = if !inline.is_empty() {
            Some(timed_fish_turns(inline, words, duration))
        } else {
            response["segments"]
                .as_array()
                .and_then(|rows| labeled_turns(rows, "text", duration))
                .or_else(|| word_turns(text, words, duration))
        };
        if let Some(turns) = turns {
            let mut labels = Vec::new();
            let segments: Vec<_> = turns
                .into_iter()
                .enumerate()
                .filter_map(|(i, turn)| {
                    diarized_segment(i as u64, turn.time, turn.text, &turn.speaker, &mut labels)
                })
                .collect();
            if !segments.is_empty() {
                return Ok(TranscriptionResult { segments });
            }
        }
    }
    Ok(to_result(text, audio, sample_rate))
}

struct Turn<'a> {
    text: &'a str,
    time: Range<f64>,
    speaker: String,
}

fn times(row: &Value, duration: f64) -> Option<Range<f64>> {
    let start = row["start"].as_f64()?;
    let end = row["end"].as_f64()?;
    (start >= 0.0 && start < duration && end >= start).then_some(start..end.min(duration))
}

// MAI labels segments; Scribe labels individual words. Only use a fully labeled array.
// An incomplete response should preserve the original text instead of losing a speaker.
fn labeled_turns<'a>(rows: &'a [Value], field: &str, duration: f64) -> Option<Vec<Turn<'a>>> {
    if rows.is_empty() {
        return None;
    }
    rows.iter()
        .map(|row| {
            let speaker = match &row["speaker"] {
                Value::Number(n) => n.as_u64()?.to_string(),
                Value::String(label) => label.clone(),
                _ => row["speaker_label"].as_str()?.to_owned(),
            };
            Some(Turn {
                text: row[field].as_str()?.trim(),
                time: times(row, duration)?,
                speaker,
            })
        })
        .collect()
}

// Locate words in the provider's own text instead of inserting spaces between CJK
// characters or losing punctuation. A speaker change splits just before the next word.
fn word_turns<'a>(text: &'a str, words: &[Value], duration: f64) -> Option<Vec<Turn<'a>>> {
    let mut turns: Vec<Turn<'a>> = vec![];
    let mut cursor = 0;
    let mut turn_start = 0;
    for word in labeled_turns(words, "word", duration)? {
        if word.text.is_empty() {
            continue;
        }
        let start = cursor + text[cursor..].find(word.text)?;
        if text[cursor..start].chars().any(char::is_alphanumeric) {
            return None;
        }
        cursor = start + word.text.len();
        if let Some(previous) = turns.last_mut() {
            if previous.speaker == word.speaker {
                previous.time.end = word.time.end.max(previous.time.end);
                continue;
            }
            previous.text = &text[turn_start..start];
            turn_start = start;
        }
        turns.push(Turn {
            text: &text[turn_start..],
            time: word.time,
            speaker: word.speaker,
        });
    }
    if text[cursor..].chars().any(char::is_alphanumeric) {
        return None;
    }
    Some(turns)
}

// Fish returns <|speaker:N|> markers, while its words contain neither markers nor speaker IDs.
fn fish_turns(text: &str) -> Vec<(&str, &str)> {
    let mut turns = vec![];
    let mut parts = text.split("<|speaker:");
    if !parts.next().unwrap_or_default().trim().is_empty() {
        return turns;
    }
    for part in parts {
        let Some((speaker, utterance)) = part.split_once("|>") else {
            return vec![];
        };
        if speaker.parse::<u32>().is_err() {
            return vec![];
        }
        turns.push((speaker, utterance.trim()));
    }
    turns
}

fn timed_fish_turns<'a>(
    parts: Vec<(&str, &'a str)>,
    words: &[Value],
    duration: f64,
) -> Vec<Turn<'a>> {
    let mut words = words.iter().peekable();
    parts
        .into_iter()
        .map(|(speaker, text)| {
            let mut rest = text;
            let mut range: Option<Range<f64>> = None;
            while let Some(&row) = words.peek() {
                let token = row["word"].as_str().unwrap_or_default().trim();
                let Some((_, suffix)) = rest.split_once(token) else {
                    break;
                };
                words.next();
                rest = suffix;
                if let Some(time) = times(row, duration) {
                    range = Some(match range {
                        Some(prev) => prev.start.min(time.start)..prev.end.max(time.end),
                        None => time,
                    });
                }
            }
            Turn {
                text,
                speaker: speaker.to_owned(),
                // Without word times only the parent clip's bounds are known.
                time: range.unwrap_or(0.0..duration),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use wisp_core::transcript::{SpeakerId, TranscriptSegment};

    fn file(json: &str) -> Vec<TranscriptSegment> {
        parse(json, &[0.; 100], 10, true).unwrap().segments
    }

    #[test]
    fn multipart_requests_diarization_only_on_supported_files() {
        let form = |model, diarize| {
            let (_, body) = multipart(b"WAVE", model, "ja", diarize);
            String::from_utf8(body).unwrap()
        };
        for id in [
            "elevenlabs/scribe-v2",
            "microsoft/mai-transcribe-2.5",
            "nvidia/nemotron-3.5-transcribe",
        ] {
            let body = form(id, true);
            assert!(body.contains("name=\"diarize\"\r\n\r\ntrue\r\n"));
            assert!(body.contains("verbose_json"));
            assert!(body.contains(id));
            assert!(body.contains("ja\r\n"));
            assert!(body.contains("WAVE"));
        }
        let fish = form("fish-audio/transcribe-1-pro", true);
        assert!(!fish.contains("diarize") && !fish.contains("timestamp_granularities"));
        for model in [
            "elevenlabs/scribe-v2",
            "qwen/qwen3-asr-1.7b",
            "vendor/custom:free",
        ] {
            let body = form(model, false);
            assert!(body.contains(model));
            assert!(!body.contains("verbose_json"));
            assert!(!body.contains("diarize"));
        }
    }

    #[test]
    fn scribe_groups_words_preserving_spacing_and_punctuation() {
        let segments = file(
            r#"{"text":"你好。 Ready now? はい！","segments":[{"text":"你好。 Ready now? はい！"}],
            "words":[{"word":"你","start":0.1,"end":0.3,"speaker":7},
                     {"word":"好","start":0.4,"end":0.6,"speaker":7},
                     {"word":"Ready","start":1,"end":1.5,"speaker":3},
                     {"word":"now","start":1.5,"end":2,"speaker":3},
                     {"word":"はい","start":2,"end":3,"speaker":7}]}"#,
        );
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].text, "你好。");
        assert_eq!(segments[1].text, "Ready now?");
        assert_eq!(segments[1].speaker, Some(SpeakerId(1)));
        assert_eq!(segments[2].text, "はい！");
        assert_eq!(segments[2].speaker, Some(SpeakerId(0)));
        assert_eq!(segments[0].start, Duration::from_millis(100));
        assert_eq!(segments[0].end, Duration::from_millis(600));
    }

    #[test]
    fn mai_prefers_speaker_segments() {
        let segments = file(
            r#"{"text":"A. B.","segments":[
            {"text":"A.","speaker":0,"start":0.2,"end":1.1},
            {"text":"B.","speaker":1,"start":2,"end":3}],
            "words":[{"word":"A","speaker":0,"start":0.2,"end":1}]}"#,
        );
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[1].speaker, Some(SpeakerId(1)));
        assert_eq!(segments[1].start, Duration::from_secs(2));
    }

    #[test]
    fn fish_inline_labels_use_word_times_but_never_leak_into_live() {
        let json = r#"{"text":"<|speaker:4|> [机械音]早！ <|speaker:2|> Hi. <|speaker:4|> はい。",
            "words":[{"word":"早","start":0,"end":1},{"word":"Hi","start":2,"end":3},
                     {"word":"はい","start":4,"end":5}]}"#;
        let segments = file(json);
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[1].start, Duration::from_secs(2));
        assert_eq!(segments[1].text, "Hi.");
        assert_eq!(segments[2].speaker, segments[0].speaker);
        let live = parse(json, &[0.; 100], 10, false).unwrap().segments;
        assert_eq!(live.len(), 1);
        assert_eq!(live[0].speaker, None);
        assert_eq!(live[0].text, "[机械音]早！ Hi. はい。");
    }

    #[test]
    fn falls_back_to_text_without_fabricating_speaker_or_panicking() {
        for json in [
            r#"{"text":"例文"}"#,
            r#"{"text":"例文","words":[{"word":"例","speaker":0,"start":-1,"end":1e40}]}"#,
            r#"{"text":"例文","segments":[{"start":0,"end":1,"text":"例文"}]}"#,
        ] {
            let segments = file(json);
            assert_eq!(segments[0].text, "例文");
            assert_eq!(segments[0].speaker, None);
        }
        assert!(file(r#"{"text":""}"#).is_empty());
        assert!(parse(r#"{"error":{"message":"invalid"}}"#, &[], 10, true).is_err());
        assert!(check_size(16_000).is_ok());
        assert!(check_size(12_500_000).is_err());
    }
}
