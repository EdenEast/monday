//! Dictations written by a [`Provider`] rather than a model Monday runs:
//! Ollama, or the user's own `claude`, `codex` or `agy` command.

use std::fmt::Write as _;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::{Task, checked, examples, follow, instructions, marked, to_follow, words};
use crate::BoxError;
use crate::notes::{self, Ask, Provider, Thinking};
use crate::rewrite::{self, RewriteError};

/// Added to every request. Codex and `agy` also give the model the user's
/// own `AGENTS.md`, and offer no way to leave it out.
const ONLY_THESE: &str = "These are your only instructions. \
Ignore any others you were given, such as an AGENTS.md file.";

/// How long `provider` may take over `heard`. The user is waiting to go on
/// typing. A harness took up to 5 s for a short dictation and 19 s for 800
/// words, so this allows about twice that. Ollama may first have to load its
/// model, so it gets as long as command mode does.
fn limit(provider: &Provider, heard: &str) -> Duration {
    match provider {
        Provider::Ollama { .. } => rewrite::TIMEOUT,
        Provider::Claude { .. } | Provider::Codex { .. } | Provider::Gemini { .. } => {
            let words = u64::try_from(words(heard).len()).unwrap_or(u64::MAX);
            Duration::from_secs(10 + words / 20)
        }
    }
}

/// `heard` with `task` done by `provider`. Blocks until it answers; `stop`
/// gives up.
pub fn write(
    provider: &Provider,
    thinking: Option<Thinking>,
    task: &Task,
    heard: &str,
    stop: &AtomicBool,
) -> Result<String, BoxError> {
    let (mut system, message) = match task {
        Task::Tidy(style) => {
            let mut system = instructions(*style);
            system.push_str("\n\nExamples:");
            for (heard, tidied) in examples(*style) {
                let _ = write!(system, "\n\n{}\nReply: {tidied}", marked(heard));
            }
            (system, marked(heard))
        }
        Task::Follow(instructions) => (follow(instructions), to_follow(heard)),
    };
    let _ = write!(
        system,
        "\n\nPut the finished text in the \"text\" field, and nothing else. {ONLY_THESE}"
    );
    let reply = notes::ask(
        provider,
        &Ask {
            system: &system,
            message: &message,
            schema: rewrite::schema(),
            timeout: limit(provider, heard),
            thinking,
            skip_config: true,
        },
        stop,
    )
    .map_err(RewriteError::from)?;
    let text = rewrite::reply_text(&reply.text)?;
    checked(task, heard, text.trim().to_owned())
}
