//! The user's own `claude` (Claude Code) and `codex` commands. They sign in
//! with the user's account, so notes and rewrites count against their
//! subscription, and Monday never holds a key.
//!
//! Each runs once per request, in an empty scratch folder, with no tools
//! (Claude) or a read-only sandbox (Codex), and without saving a session.
//! The request goes in on stdin: Windows limits a command line to about
//! 32,000 characters, which a long meeting exceeds.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use serde::Deserialize;
use serde_json::Value;

use super::{Ask, NotesError, Reply};
use crate::process::{self, Output, RunError};

/// Sends `ask` to Claude Code. Its JSON messages carry the reply, checked
/// against the schema, and the model that wrote it.
pub(super) fn claude(
    model: Option<&str>,
    ask: &Ask<'_>,
    stop: &AtomicBool,
) -> Result<Reply, NotesError> {
    let scratch = Scratch::new()?;
    let schema = ask.schema.to_string();
    let mut args = vec![
        "-p",
        "--output-format",
        "json",
        // Every message, not just the result: the reply's own message names
        // the model that wrote it.
        "--verbose",
        "--json-schema",
        &schema,
        // No tools, MCP servers or user settings: it only reads the
        // request and answers.
        "--tools",
        "",
        "--strict-mcp-config",
        "--setting-sources",
        "",
        "--no-session-persistence",
        "--system-prompt",
        ask.system,
    ];
    if let Some(model) = model {
        args.extend(["--model", model]);
    }
    let output = run(
        "claude",
        &args,
        ask.message,
        scratch.path(),
        ask.timeout,
        stop,
    )?;
    claude_reply(&output.stdout, model).unwrap_or_else(|| Err(failure(&output, "claude")))
}

/// Reads Claude Code's messages; `None` if they are not what it writes. The
/// result's `modelUsage` is no guide to the writer, as Claude Code may use a
/// small model on the side.
fn claude_reply(stdout: &str, asked: Option<&str>) -> Option<Result<Reply, NotesError>> {
    #[derive(Deserialize)]
    #[serde(tag = "type", rename_all = "lowercase")]
    enum Message {
        Assistant {
            message: Written,
        },
        Result {
            #[serde(default)]
            is_error: bool,
            #[serde(default)]
            result: String,
            structured_output: Option<Value>,
        },
        #[serde(other)]
        Other,
    }
    #[derive(Deserialize)]
    struct Written {
        model: String,
    }
    let mut writer = asked.map(str::to_owned);
    for message in serde_json::from_str::<Vec<Message>>(stdout).ok()? {
        match message {
            Message::Assistant { message } => writer = Some(message.model),
            Message::Result {
                is_error: true,
                result,
                ..
            } => return Some(Err(NotesError::Provider(format!("Claude: {result}")))),
            Message::Result {
                result,
                structured_output,
                ..
            } => {
                return Some(Ok(Reply {
                    text: structured_output.map_or(result, |json| json.to_string()),
                    model: writer,
                }));
            }
            Message::Other => {}
        }
    }
    None
}

/// Sends `ask` to Codex. Codex has no system prompt of its own, so the
/// rules go before the message, and it writes its last message, checked
/// against the schema, to a file.
pub(super) fn codex(
    model: Option<&str>,
    ask: &Ask<'_>,
    stop: &AtomicBool,
) -> Result<Reply, NotesError> {
    let scratch = Scratch::new()?;
    let schema_file = scratch.path().join("schema.json");
    let reply_file = scratch.path().join("reply.json");
    std::fs::write(&schema_file, ask.schema.to_string()).map_err(|error| scratch_error(&error))?;
    let folder = scratch.path().to_string_lossy().into_owned();
    let schema_arg = schema_file.to_string_lossy().into_owned();
    let reply_arg = reply_file.to_string_lossy().into_owned();
    let mut args = vec![
        "exec",
        "--skip-git-repo-check",
        "--sandbox",
        "read-only",
        "--ephemeral",
        "-C",
        &folder,
        "--output-schema",
        &schema_arg,
        "-o",
        &reply_arg,
    ];
    if let Some(model) = model {
        args.extend(["-m", model]);
    }
    // The prompt is read from stdin.
    args.push("-");
    let input = format!("{}\n\n{}", ask.system, ask.message);
    let output = run("codex", &args, &input, scratch.path(), ask.timeout, stop)?;
    match std::fs::read_to_string(&reply_file) {
        Ok(text) if output.status.success() && !text.trim().is_empty() => Ok(Reply {
            text,
            model: model.map(str::to_owned),
        }),
        _ => Err(failure(&output, "codex")),
    }
}

/// The command did not answer: its last words on stderr say why.
fn failure(output: &Output, program: &str) -> NotesError {
    let said = if output.stderr.trim().is_empty() {
        &output.stdout
    } else {
        &output.stderr
    };
    let last: Vec<&str> = said
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let tail = last[last.len().saturating_sub(3)..].join(" ");
    NotesError::Provider(format!("{program} failed ({}): {tail}", output.status))
}

/// Runs a provider's command with `input` on stdin, in `folder`, with the
/// provider's wording for each way it can fail.
fn run(
    program: &str,
    args: &[&str],
    input: &str,
    folder: &Path,
    timeout: Duration,
    stop: &AtomicBool,
) -> Result<Output, NotesError> {
    process::run(program, args, Some(input), Some(folder), timeout, stop).map_err(|error| {
        match error {
            RunError::Stopped => NotesError::Cancelled,
            RunError::NotFound => NotesError::Provider(format!(
                "The {program} command was not found. Install it and sign in, \
                 or choose another provider."
            )),
            RunError::Spawn(error) => {
                NotesError::Provider(format!("Could not run {program}: {error}"))
            }
            RunError::Wait(error) => NotesError::Provider(format!("{program}: {error}")),
            RunError::TimedOut(timeout) => NotesError::Provider(format!(
                "{program} took longer than {}",
                if timeout.as_secs() >= 120 {
                    format!("{} minutes", timeout.as_secs() / 60)
                } else {
                    format!("{} seconds", timeout.as_secs())
                }
            )),
        }
    })
}

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, NotesError> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "monday-notes-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).map_err(|error| scratch_error(&error))?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch_error(error: &io::Error) -> NotesError {
    NotesError::Provider(format!("could not make a scratch folder: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_notes_are_credited_to_the_model_that_replied() {
        // A short reply, beside a small model that wrote more.
        let stdout = r#"[
            {"type": "system", "subtype": "init", "model": "claude-opus-5-5"},
            {"type": "assistant", "message": {"model": "claude-opus-5-5", "content": []}},
            {"type": "rate_limit_event"},
            {"type": "result", "is_error": false, "result": "",
             "structured_output": {"summary": []},
             "modelUsage": {"claude-haiku-5-5": {"outputTokens": 300},
                            "claude-opus-5-5": {"outputTokens": 60}}}
        ]"#;
        let reply = claude_reply(stdout, None).unwrap().unwrap();
        assert_eq!(reply.model.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(reply.text, r#"{"summary":[]}"#);
    }

    #[test]
    fn a_claude_error_keeps_its_message() {
        let stdout = r#"[{"type": "result", "is_error": true, "result": "No such model."}]"#;
        let Some(Err(error)) = claude_reply(stdout, Some("nope")) else {
            panic!("expected an error");
        };
        assert!(error.to_string().contains("No such model."), "{error}");
        assert!(claude_reply("not JSON", None).is_none());
    }
}
