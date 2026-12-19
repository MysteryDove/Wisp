//! Manual OpenRouter checks. Never capture live audio, reuse conversation history,
//! retry a billable request, or forward the API's raw error body to the UI.
use serde::Deserialize;
use std::{io::Read, time::Duration};

const BASE: &str = "https://openrouter.ai/api/v1";
// Synthetic "Hello. This is a test." generated locally with FFmpeg's flite (slt).
const SPEECH: &[u8] = include_bytes!("../assets/connection-test.wav");

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProbeKind {
    Stt,
    Assist,
}

fn payload(model: &str, kind: ProbeKind) -> (&'static str, String, Vec<u8>) {
    match kind {
        ProbeKind::Stt => {
            let (mime, body) = super::openrouter::multipart(SPEECH, model, "", false);
            ("audio/transcriptions", mime, body)
        }
        ProbeKind::Assist => {
            let body = serde_json::json!({
                "model": model,
                "messages": [{"role": "user", "content": "Reply only with OK."}],
                "max_tokens": 64,
                "stream": false
            });
            (
                "chat/completions",
                "application/json".into(),
                body.to_string().into_bytes(),
            )
        }
    }
}

fn output(json: &str, kind: ProbeKind) -> Result<String, &'static str> {
    let text = match kind {
        ProbeKind::Stt => super::parse_openai_transcription(json),
        ProbeKind::Assist => super::parse_chat_completion(json),
    }
    .map_err(|_| "response")?;
    let text = text.trim();
    if text.is_empty() {
        return Err("empty");
    }
    Ok(text.chars().take(100).collect())
}

pub fn probe_openrouter(key: &str, model: &str, kind: ProbeKind) -> Result<String, &'static str> {
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("auth");
    }
    if model.len() > 200
        || !model.contains('/')
        || model.ends_with(":batch")
        || !model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"~/-_.:".contains(&b))
    {
        return Err("model");
    }
    let (endpoint, mime, body) = payload(model, kind);
    let response = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(40))
        .build()
        .post(&format!("{BASE}/{endpoint}"))
        .set("Authorization", &format!("Bearer {key}"))
        .set("Content-Type", &mime)
        .send_bytes(&body)
        .map_err(|e| match e {
            ureq::Error::Status(401, _) => "auth",
            ureq::Error::Status(402, _) => "credits",
            ureq::Error::Status(400 | 403 | 404 | 422, _) => "model",
            ureq::Error::Status(429, _) => "rate",
            ureq::Error::Status(_, _) => "service",
            ureq::Error::Transport(_) => "network",
        })?;
    if response.status() != 200 {
        return Err("service");
    }
    let mut json = String::new();
    response
        .into_reader()
        .take(512 * 1024)
        .read_to_string(&mut json)
        .map_err(|_| "network")?;
    output(&json, kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_uses_exact_model_and_fixed_input() {
        let (endpoint, mime, bytes) = payload("org/voice", ProbeKind::Stt);
        assert_eq!(endpoint, "audio/transcriptions");
        assert!(mime.starts_with("multipart/form-data"));
        assert!(bytes.windows(9).any(|w| w == b"org/voice"));
        assert!(bytes.windows(4).any(|w| w == b"RIFF"));
        let mut reader = hound::WavReader::new(SPEECH).unwrap();
        assert_eq!(reader.spec().sample_rate, 16000);
        assert_eq!(reader.spec().channels, 1);
        assert!(reader
            .samples::<i16>()
            .any(|s| s.unwrap().unsigned_abs() > 500));
        let (endpoint, _, bytes) = payload("~org/mini:free", ProbeKind::Assist);
        assert_eq!(endpoint, "chat/completions");
        let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(body["model"], "~org/mini:free");
        assert_eq!(body["messages"].as_array().unwrap().len(), 1);
        assert_eq!(body["max_tokens"], 64);
    }

    #[test]
    fn a_successful_status_is_not_enough() {
        assert_eq!(
            output(r#"{"text":" Hello. "}"#, ProbeKind::Stt).unwrap(),
            "Hello."
        );
        assert_eq!(
            output(
                r#"{"choices":[{"message":{"content":"OK"}}]}"#,
                ProbeKind::Assist
            )
            .unwrap(),
            "OK"
        );
        assert_eq!(output(r#"{"choices":[]}"#, ProbeKind::Assist), Err("empty"));
        assert_eq!(output(r#"{"text":" "}"#, ProbeKind::Stt), Err("empty"));
        assert_eq!(
            output(r#"{"error":"secret"}"#, ProbeKind::Stt),
            Err("response")
        );
        assert_eq!(
            probe_openrouter("fake", "org/x\r\n", ProbeKind::Stt),
            Err("model")
        );
    }
}
