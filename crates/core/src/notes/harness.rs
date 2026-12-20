//! The commands behind the Claude, Codex and Gemini providers: whether each
//! is installed and signed in, which models it offers, and signing in.
//!
//! [`check`] only looks. It never sends a prompt, starts an MCP server or
//! opens a sign-in.

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use serde::Deserialize;

use super::{ProviderKind, Thinking};
use crate::process::{self, Output, RunError};

/// How long one look at a command may take.
const CHECK_TIMEOUT: Duration = Duration::from_secs(15);

/// A provider that is a command on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Harness {
    Claude,
    Codex,
    Gemini,
}

/// Whether a harness can be asked to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Readiness {
    Ready,
    SignedOut,
    NotInstalled,
    /// It could not say, and why.
    Unknown(String),
}

/// A model a harness offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessModel {
    /// What its command calls it.
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HarnessStatus {
    pub harness: Harness,
    pub readiness: Readiness,
    /// Newest and best suited first. Never empty for a harness that is
    /// ready, except when Gemini's list could not be read.
    pub models: Vec<HarnessModel>,
}

impl Harness {
    pub const ALL: [Self; 3] = [Self::Claude, Self::Codex, Self::Gemini];

    pub fn kind(self) -> ProviderKind {
        match self {
            Self::Claude => ProviderKind::Claude,
            Self::Codex => ProviderKind::Codex,
            Self::Gemini => ProviderKind::Gemini,
        }
    }

    /// The command it runs.
    pub fn program(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Gemini => "agy",
        }
    }

    /// The model and thinking suggested for dictation, where a quick answer
    /// matters more than a clever one. `None` picks the first model listed.
    pub fn suggested(self) -> (Option<&'static str>, Option<Thinking>) {
        match self {
            Self::Claude => (Some("claude-haiku-5-5"), Some(Thinking::Low)),
            Self::Codex => (Some("gpt-6-luna"), Some(Thinking::Low)),
            Self::Gemini => (Some("gemini-helium-low"), None),
        }
    }

    /// Whether the thinking level is chosen beside the model. Gemini makes
    /// each level a model of its own.
    pub fn has_thinking(self) -> bool {
        self != Self::Gemini
    }

    fn sign_in_args(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &["auth", "login"],
            Self::Codex | Self::Gemini => &["login"],
        }
    }
}

/// Looks at one harness. Takes up to a few seconds, so call it off the UI's
/// thread.
pub fn check(harness: Harness) -> HarnessStatus {
    let (readiness, models) = match harness {
        Harness::Claude => (
            readiness(run(harness, &["auth", "status"]), |output| {
                claude_signed_in(&output.stdout)
            }),
            listed(&[
                ("claude-haiku-5-5", "Claude Haiku 5.5"),
                ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
                ("claude-opus-5-5", "Claude Opus 5.5"),
                ("claude-fable-5-2", "Claude Fable 5.2"),
            ]),
        ),
        Harness::Codex => {
            let readiness = readiness(run(harness, &["login", "status"]), |output| {
                Some(output.status.success())
            });
            let models = if readiness == Readiness::Ready {
                run(harness, &["debug", "models"])
                    .ok()
                    .and_then(|output| codex_models(&output.stdout))
            } else {
                None
            };
            // `debug models` is not a promise, so there is a list without it.
            let models = models.unwrap_or_else(|| {
                listed(&[
                    ("gpt-6-luna", "GPT-6 Luna"),
                    ("gpt-6-sol", "GPT-6 Sol"),
                    ("gpt-6-astra", "GPT-6 Astra"),
                ])
            });
            (readiness, models)
        }
        Harness::Gemini => {
            let listing = run(harness, &["models"]);
            let models = listing
                .as_ref()
                .map_or_else(|_| Vec::new(), |output| gemini_models(&output.stdout));
            let found = !models.is_empty();
            // It refuses to list models while signed out.
            (readiness(listing, |_| Some(found)), models)
        }
    };
    HarnessStatus {
        harness,
        readiness,
        models,
    }
}

/// Opens the harness's own sign-in, which goes on in the browser. Monday
/// never sees the account. Does not wait for it to finish.
pub fn sign_in(harness: Harness) -> std::io::Result<()> {
    let mut command = std::process::Command::new(harness.program());
    command.args(harness.sign_in_args());
    #[cfg(windows)]
    {
        // A window of its own, as some sign-ins ask for a code to be pasted.
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
        command.creation_flags(CREATE_NEW_CONSOLE);
    }
    #[cfg(not(windows))]
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = command.spawn()?;
    std::thread::Builder::new()
        .name("harness-sign-in".into())
        .spawn(move || {
            let _ = child.wait();
        })?;
    Ok(())
}

fn run(harness: Harness, args: &[&str]) -> Result<Output, RunError> {
    process::run(
        harness.program(),
        args,
        None,
        Some(&std::env::temp_dir()),
        CHECK_TIMEOUT,
        &AtomicBool::new(false),
    )
}

/// What `output` says, when `signed_in` can read it.
fn readiness(
    output: Result<Output, RunError>,
    signed_in: impl FnOnce(&Output) -> Option<bool>,
) -> Readiness {
    match output {
        Ok(output) => match signed_in(&output) {
            Some(true) => Readiness::Ready,
            Some(false) => Readiness::SignedOut,
            None => Readiness::Unknown("it gave an answer Monday cannot read".into()),
        },
        Err(RunError::NotFound) => Readiness::NotInstalled,
        Err(error) => Readiness::Unknown(error.to_string()),
    }
}

fn claude_signed_in(stdout: &str) -> Option<bool> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Status {
        logged_in: bool,
    }
    serde_json::from_str::<Status>(stdout)
        .ok()
        .map(|status| status.logged_in)
}

/// The models `codex debug models` shows in its own picker.
fn codex_models(stdout: &str) -> Option<Vec<HarnessModel>> {
    #[derive(Deserialize)]
    struct Listing {
        models: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        slug: String,
        display_name: Option<String>,
        visibility: Option<String>,
    }
    let listing: Listing = serde_json::from_str(stdout).ok()?;
    let models: Vec<HarnessModel> = listing
        .models
        .into_iter()
        .filter(|entry| entry.visibility.as_deref() != Some("hide"))
        .map(|entry| HarnessModel {
            name: entry.display_name.unwrap_or_else(|| entry.slug.clone()),
            id: entry.slug,
        })
        .collect();
    (!models.is_empty()).then_some(models)
}

/// The Gemini models in `agy models`, one `id<tab>name` a line. It also
/// lists Claude models and an orchestrator that starts other agents.
fn gemini_models(stdout: &str) -> Vec<HarnessModel> {
    stdout
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(id, name)| (id.trim(), name.trim()))
        .filter(|(id, _)| id.starts_with("gemini-") && !id.contains("orchestrator"))
        .map(|(id, name)| HarnessModel {
            id: id.to_owned(),
            name: name.to_owned(),
        })
        .collect()
}

fn listed(models: &[(&str, &str)]) -> Vec<HarnessModel> {
    models
        .iter()
        .map(|&(id, name)| HarnessModel {
            id: id.to_owned(),
            name: name.to_owned(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_says_whether_it_is_signed_in() {
        assert_eq!(
            claude_signed_in(r#"{"loggedIn": true, "planTier": "pro"}"#),
            Some(true)
        );
        assert_eq!(claude_signed_in(r#"{"loggedIn": false}"#), Some(false));
        assert_eq!(claude_signed_in("Not logged in"), None);
    }

    #[test]
    fn codex_lists_the_models_it_shows() {
        let stdout = r#"{"models": [
            {"slug": "gpt-6-luna", "display_name": "GPT-6 Luna", "visibility": "list"},
            {"slug": "codex-auto-review", "display_name": "Review", "visibility": "hide"},
            {"slug": "gpt-6-sol"}
        ]}"#;
        let ids: Vec<String> = codex_models(stdout)
            .unwrap()
            .into_iter()
            .map(|model| format!("{} {}", model.id, model.name))
            .collect();
        assert_eq!(ids, ["gpt-6-luna GPT-6 Luna", "gpt-6-sol gpt-6-sol"]);
        assert_eq!(codex_models("{}"), None);
    }

    #[test]
    fn only_geminis_own_models_are_offered() {
        let stdout = "Fetching available models...\n\
            gemini-helium-low\tGemini Helium (Low)\n\
            gemini-pro-orchestrator\tOrchestrator (Carbon)\n\
            claude-opus-5-5-low\tClaude Opus 5.5 (Low)\n";
        assert_eq!(
            gemini_models(stdout),
            listed(&[("gemini-helium-low", "Gemini Helium (Low)")])
        );
        assert!(gemini_models("Please sign in.").is_empty());
    }
}
