//! Ollama, through its own API rather than its OpenAI-style one. Only its
//! own API takes a context size, and Ollama's default is small: a long
//! transcript would otherwise lose its start without any error.

use std::time::Duration;

use serde::Deserialize;
use serde_json::json;

use super::{Ask, NotesError, Reply, unless_stopped};

/// How long listing the models may take.
const LIST_TIMEOUT: Duration = Duration::from_secs(5);

/// The models Ollama has installed, by name, sorted.
pub fn models(url: &str) -> Result<Vec<String>, NotesError> {
    #[derive(Deserialize)]
    struct Tags {
        models: Vec<Tag>,
    }
    #[derive(Deserialize)]
    struct Tag {
        name: String,
    }
    let body = call(url, "/api/tags", None, LIST_TIMEOUT)?;
    let tags: Tags = serde_json::from_str(&body)
        .map_err(|error| NotesError::Provider(format!("Ollama's model list: {error}")))?;
    let mut names: Vec<String> = tags.models.into_iter().map(|tag| tag.name).collect();
    names.sort();
    Ok(names)
}

/// Sends `ask` to `model` and returns its reply.
pub(super) fn chat(
    url: &str,
    model: &str,
    ask: &Ask<'_>,
    stop: &std::sync::atomic::AtomicBool,
) -> Result<Reply, NotesError> {
    #[derive(Deserialize)]
    struct Chat {
        message: Message,
    }
    #[derive(Deserialize)]
    struct Message {
        content: String,
    }
    let body = json!({
        "model": model,
        "stream": false,
        // Thinking models would spend their time and context on it.
        "think": false,
        "format": ask.schema,
        "options": { "num_ctx": context_size(ask.system.len() + ask.message.len()) },
        "messages": [
            { "role": "system", "content": ask.system },
            { "role": "user", "content": ask.message },
        ],
    })
    .to_string();
    let url = url.to_owned();
    let timeout = ask.timeout;
    let reply = unless_stopped(stop, move || call(&url, "/api/chat", Some(&body), timeout))?;
    let chat: Chat = serde_json::from_str(&reply)
        .map_err(|error| NotesError::BadReply(format!("Ollama answered oddly: {error}")))?;
    Ok(Reply {
        text: chat.message.content,
        model: Some(model.to_owned()),
    })
}

/// The context window for a request of `chars` characters, in tokens:
/// room for the request at about three characters a token, plus the reply.
/// A rewrite's reply is about as long as its selection, which the floor
/// covers for any selection worth speaking a command over.
/// Rounded up to a multiple of 4096, between 8192 and 131072.
fn context_size(chars: usize) -> u32 {
    const STEP: usize = 4096;
    let tokens = chars / 3 + STEP;
    let rounded = tokens.div_ceil(STEP) * STEP;
    u32::try_from(rounded.clamp(8192, 131_072)).unwrap_or(131_072)
}

/// GETs (no body) or POSTs (a JSON body) `path` and returns the reply's
/// text. Ollama's own errors, such as a missing model, become messages.
fn call(
    url: &str,
    path: &str,
    body: Option<&str>,
    timeout: Duration,
) -> Result<String, NotesError> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .build()
        .new_agent();
    let address = format!("{}{path}", url.trim_end_matches('/'));
    let response = match body {
        Some(body) => agent
            .post(&address)
            .header("Content-Type", "application/json")
            .send(body),
        None => agent.get(&address).call(),
    };
    let mut response = response.map_err(|error| {
        NotesError::Provider(format!(
            "Could not reach Ollama at {url}: {error}. Start Ollama, or choose another provider."
        ))
    })?;
    let status = response.status();
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|error| NotesError::Provider(format!("Ollama's reply: {error}")))?;
    if !status.is_success() {
        #[derive(Deserialize)]
        struct Failure {
            error: String,
        }
        let why = serde_json::from_str::<Failure>(&text).map_or(text, |failure| failure.error);
        return Err(NotesError::Provider(format!("Ollama: {why}")));
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_context_fits_the_transcript_and_the_reply() {
        assert_eq!(context_size(0), 8192);
        // An hour of talk is about 50,000 characters.
        // 16,666 tokens of request and 4,096 of reply.
        assert_eq!(context_size(50_000), 24_576);
        assert_eq!(context_size(10_000_000), 131_072);
    }
}
