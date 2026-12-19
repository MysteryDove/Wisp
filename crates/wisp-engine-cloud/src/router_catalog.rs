//! Read the authenticated directory, never a public fallback that ignores account restrictions.
//! https://openrouter.ai/openapi.json (listModelsUser)
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, io::Read, time::Duration};

const URL: &str = "https://openrouter.ai/api/v1/models/user?output_modalities=text,transcription";

#[derive(Serialize)]
pub struct RouterModel {
    id: String,
    name: String,
}

#[derive(Default, Serialize)]
pub struct RouterCatalog {
    stt: Vec<RouterModel>,
    assist: Vec<RouterModel>,
}

#[derive(Deserialize)]
struct Response {
    data: Vec<Model>,
}

#[derive(Deserialize)]
struct Model {
    id: String,
    #[serde(default)]
    name: String,
    architecture: Architecture,
}

#[derive(Deserialize)]
struct Architecture {
    input_modalities: Vec<String>,
    output_modalities: Vec<String>,
}

fn parse(reader: impl Read) -> Result<RouterCatalog, &'static str> {
    let response: Response = serde_json::from_reader(std::io::BufReader::new(reader))
        .map_err(|e| if e.is_io() { "network" } else { "format" })?;
    let mut result = RouterCatalog::default();
    let mut seen = HashSet::new();
    for model in response.data {
        let id = model.id;
        if id.is_empty() || id.ends_with(":batch") || !seen.insert(id.clone()) {
            continue;
        }
        let arch = model.architecture;
        // A chat model that accepts audio is not an audio/transcriptions model.
        // Skip generators whose output includes images or other non-text media.
        let target = if arch.input_modalities.iter().any(|s| s == "audio")
            && arch.output_modalities.iter().any(|s| s == "transcription")
        {
            &mut result.stt
        } else if arch.input_modalities.iter().any(|s| s == "text")
            && arch.output_modalities == ["text"]
        {
            &mut result.assist
        } else {
            continue;
        };
        let name = if model.name.trim().is_empty() {
            id.clone()
        } else {
            model.name
        };
        target.push(RouterModel { id, name });
    }
    Ok(result)
}

/// One non-billable GET both tests authentication and loads the account's catalog.
/// Keep credentials, response bodies and transport diagnostics out of IPC errors.
pub fn discover_openrouter(key: &str) -> Result<RouterCatalog, &'static str> {
    let key = key.trim();
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("auth");
    }
    let response = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout(Duration::from_secs(20))
        .build()
        .get(URL)
        .set("Authorization", &format!("Bearer {key}"))
        .set("Accept", "application/json")
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(401 | 403, _) => "auth",
            ureq::Error::Status(429, _) => "rate",
            ureq::Error::Status(_, _) => "service",
            ureq::Error::Transport(_) => "network",
        })?;
    if response.status() != 200 {
        return Err("service");
    }
    parse(response.into_reader().take(16 * 1024 * 1024))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_by_capability_and_omits_batch_and_media_generators() {
        let data = [
            ("a/stt", "audio", vec!["transcription"]),
            ("a/stt", "audio", vec!["transcription"]),
            ("b/llm:free", "text", vec!["text"]),
            ("c/speech", "audio", vec!["text"]),
            ("d/paint", "text", vec!["image", "text"]),
            ("e/offline:batch", "audio", vec!["transcription"]),
            ("f/vector", "text", vec!["embeddings"]),
        ]
        .map(|(id, input, output)| {
            serde_json::json!({
                "id": id, "architecture": {"input_modalities":[input], "output_modalities":output}
            })
        });
        let wire = serde_json::json!({"data": data}).to_string();
        let catalog = parse(wire.as_bytes()).unwrap();
        assert_eq!(catalog.stt.len(), 1);
        assert_eq!(catalog.stt[0].id, "a/stt");
        assert_eq!(catalog.assist.len(), 1);
        assert_eq!(catalog.assist[0].name, "b/llm:free");
    }

    #[test]
    fn bad_credentials_and_invalid_responses_never_echo_payloads() {
        assert_eq!(discover_openrouter("bad\nsecret").err(), Some("auth"));
        assert_eq!(
            parse(br#"{"error":"secret"}"#.as_slice()).err(),
            Some("format")
        );
        assert!(parse(br#"{"data":[]}"#.as_slice())
            .unwrap()
            .assist
            .is_empty());
    }
}
