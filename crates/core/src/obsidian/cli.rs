//! The only code that runs the `obsidian` command and reads its replies.
//!
//! What the CLI does (spike, 2026-12-18, Obsidian 1.14.5 and 1.15.1):
//! - `vault=` works only as the first argument; anywhere else it is ignored
//!   and the active vault is used. [`Cli`] builds every argument list, so it
//!   always comes first.
//! - On Windows the CLI is `Obsidian.com`. `Obsidian.exe` (what a bare
//!   `obsidian` runs from Rust) is the app itself: it starts every reply
//!   with an extra `\r\n` and prints nothing for `open`. So Monday runs
//!   `obsidian.com` there, and drops a leading `\r\n` in case someone points
//!   it at the `.exe` (checked on 1.15.1).
//! - Exit codes: 1 with "unable to find Obsidian" on stderr when Obsidian is
//!   not running; 0 for every other outcome, success or not.
//! - Failures are printed on stdout: `Error: …`, `Vault not found.`, or
//!   `Command line interface is not enabled…`.
//! - For about 0.3 s after Obsidian starts, every command answers
//!   `Error: Command "…" not found`. Retried once.
//! - `eval` runs its code as an async function body only when the code
//!   contains `await`. Otherwise it evaluates it as an expression, and
//!   `return` is "Illegal return statement" (checked on 1.15.1).
//! - Every argument has `\n` and `\t` rewritten, and one argument is capped
//!   at 128 KiB. So content never goes in an argument: [`Loader`] carries
//!   only two file paths, and refuses backslashes.

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::{MIN_VERSION, ObsidianError, VaultName};
use crate::process::{self, RunError};

/// How long one CLI call may take. Calls take about 10 ms; a note scan in a
/// large vault takes longer.
const TIMEOUT: Duration = Duration::from_secs(30);
/// How long to wait before the one retry after the startup race.
const STARTUP_RETRY: Duration = Duration::from_secs(1);

/// The CLI for one vault, or for the active one.
pub(super) struct Cli<'a> {
    program: &'a Path,
    vault: Option<&'a VaultName>,
}

/// The `code=` argument of `eval`: a loader that reads the script and the
/// payload from files. Built only by [`Loader::new`], which refuses
/// backslashes, so the CLI's rewriting of `\n` and `\t` cannot change it.
pub(super) struct Loader(String);

impl Loader {
    /// `script` and `payload` are absolute paths. Windows paths are written
    /// with `/`, which Node accepts.
    pub(super) fn new(script: &Path, payload: &Path) -> Result<Self, ObsidianError> {
        let script = js_path(script)?;
        let payload = js_path(payload)?;
        Ok(Self(format!(
            "const fs=require('fs');const m={{exports:null}};\
             new Function('module','require',fs.readFileSync({script},'utf8'))(m,require);\
             return JSON.stringify(await m.exports(app,JSON.parse(fs.readFileSync({payload},'utf8'))));"
        )))
    }
}

/// A path as a JavaScript string literal with no backslash in it.
fn js_path(path: &Path) -> Result<String, ObsidianError> {
    let text = path.to_string_lossy().replace('\\', "/");
    if text.contains(['\'', '\n', '\r']) {
        return Err(ObsidianError::Refused(format!(
            "Monday's temporary folder has a character the Obsidian command line cannot carry: {text}"
        )));
    }
    Ok(format!("'{text}'"))
}

impl<'a> Cli<'a> {
    pub(super) fn new(program: &'a Path, vault: Option<&'a VaultName>) -> Self {
        Self { program, vault }
    }

    /// Checks that Obsidian is up and new enough. Also the cheap probe the
    /// retry loop uses: about 10 ms when Obsidian is closed.
    pub(super) fn version(&self) -> Result<(), ObsidianError> {
        let reply = self.run(&["version"])?;
        let found = parse_version(&reply);
        match found {
            Some(version) if version >= MIN_VERSION => Ok(()),
            _ => Err(ObsidianError::TooOld(reply.trim().to_owned())),
        }
    }

    /// The name of the vault this CLI talks to.
    pub(super) fn vault_name(&self) -> Result<String, ObsidianError> {
        // An expression: without `await`, `return` is refused.
        let name = self.eval_value("app.vault.getName()")?;
        if name.is_empty() {
            return Err(ObsidianError::Refused("Obsidian named no vault".into()));
        }
        Ok(name)
    }

    /// The vault's template names. Empty when it has none.
    pub(super) fn templates(&self) -> Result<Vec<String>, ObsidianError> {
        let reply = self.run(&["templates"])?;
        Ok(reply
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && !l.starts_with("No templates"))
            .map(str::to_owned)
            .collect())
    }

    /// A template's text with `{{date}}`, `{{time}}` and `{{title}}` filled
    /// in. `title` must not contain a backslash (file names never do).
    pub(super) fn template(&self, name: &str, title: &str) -> Result<String, ObsidianError> {
        let name = format!("name={name}");
        let title = format!("title={title}");
        let mut text = self.run(&["template:read", &name, &title, "resolve"])?;
        if !text.is_empty() {
            text.push('\n');
        }
        Ok(text)
    }

    /// Runs `loader` with `eval` and returns what its script returned.
    pub(super) fn eval(&self, loader: &Loader) -> Result<String, ObsidianError> {
        self.eval_value(&loader.0)
    }

    /// Opens the note in Obsidian.
    pub(super) fn open(&self, path: &str) -> Result<(), ObsidianError> {
        let path = format!("path={path}");
        let reply = self.run(&["open", &path])?;
        if reply.starts_with("Opened:") {
            Ok(())
        } else {
            Err(ObsidianError::Refused(first_line(&reply).to_owned()))
        }
    }

    fn eval_value(&self, code: &str) -> Result<String, ObsidianError> {
        let code = format!("code={code}");
        let reply = self.run(&["eval", &code])?;
        match reply.strip_prefix("=> ") {
            Some(value) => Ok(value.to_owned()),
            None if reply == "=>" => Ok(String::new()),
            None => Err(ObsidianError::Refused(first_line(&reply).to_owned())),
        }
    }

    /// Runs the CLI with `vault=` first, and retries once on the startup
    /// race.
    fn run(&self, args: &[&str]) -> Result<String, ObsidianError> {
        let vault = self.vault.map(|v| format!("vault={}", v.as_str()));
        let command: Vec<&str> = vault
            .as_deref()
            .into_iter()
            .chain(args.iter().copied())
            .collect();
        let never = AtomicBool::new(false);
        for attempt in 0..2 {
            let output = process::run(self.program, &command, None, None, TIMEOUT, &never)
                .map_err(|error| run_error(self.program, &error))?;
            match classify(
                output.status.code(),
                &output.stdout,
                &output.stderr,
                self.vault,
            ) {
                Outcome::Starting if attempt == 0 => std::thread::sleep(STARTUP_RETRY),
                Outcome::Starting => return Err(ObsidianError::NotRunning),
                Outcome::Reply(reply) => return Ok(reply),
                Outcome::Failed(error) => return Err(error),
            }
        }
        Err(ObsidianError::NotRunning)
    }
}

fn run_error(program: &Path, error: &RunError) -> ObsidianError {
    match error {
        RunError::NotFound => ObsidianError::NotInstalled,
        RunError::TimedOut(after) => ObsidianError::Refused(format!(
            "{} did not answer within {} seconds",
            program.display(),
            after.as_secs()
        )),
        other => ObsidianError::Refused(other.to_string()),
    }
}

/// What one CLI call came to.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Reply(String),
    /// Obsidian is starting and does not know its commands yet.
    Starting,
    Failed(ObsidianError),
}

/// Pure: the exit code and streams of one call, sorted by what they mean.
fn classify(code: Option<i32>, stdout: &str, stderr: &str, vault: Option<&VaultName>) -> Outcome {
    let reply = stdout.strip_prefix("\r\n").unwrap_or(stdout);
    let reply = reply.strip_suffix('\n').unwrap_or(reply);
    let reply = reply.strip_suffix('\r').unwrap_or(reply);
    let first = first_line(reply);
    match code {
        Some(0) => {
            if first.starts_with("Command line interface is not enabled") {
                Outcome::Failed(ObsidianError::CliOff)
            } else if first == "Vault not found." {
                Outcome::Failed(ObsidianError::VaultMissing(
                    vault.map_or_else(String::new, |v| v.as_str().to_owned()),
                ))
            } else if first.starts_with("Error: Command \"") && first.contains("not found") {
                Outcome::Starting
            } else if first.starts_with("Error:") {
                Outcome::Failed(ObsidianError::Refused(
                    first.trim_start_matches("Error:").trim().to_owned(),
                ))
            } else {
                Outcome::Reply(reply.to_owned())
            }
        }
        Some(1) if stderr.contains("unable to find Obsidian") => {
            Outcome::Failed(ObsidianError::NotRunning)
        }
        // A shell wrapper's "command not found".
        Some(127) => Outcome::Failed(ObsidianError::NotInstalled),
        _ => {
            let said = if stderr.trim().is_empty() {
                stdout
            } else {
                stderr
            };
            Outcome::Failed(ObsidianError::Refused(format!(
                "obsidian exited with {}: {}",
                code.map_or_else(|| "a signal".to_owned(), |c| c.to_string()),
                first_line(said.trim())
            )))
        }
    }
}

/// The first line that is not blank, so a reason is never empty.
fn first_line(text: &str) -> &str {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
}

/// `1.15.1 (installer 1.14.5)` → `(1, 15, 1)`.
fn parse_version(reply: &str) -> Option<(u32, u32, u32)> {
    let word = reply.split_whitespace().next()?;
    let mut parts = word.split('.').map(|p| p.parse::<u32>().ok());
    Some((
        parts.next()??,
        parts.next()??,
        parts.next().flatten().unwrap_or(0),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(stdout: &str) -> Outcome {
        classify(Some(0), stdout, "", None)
    }

    // The replies below are the spike's recorded output (logs/check-*.txt).

    #[test]
    fn successes_are_replies_without_the_trailing_newline() {
        assert_eq!(reply("=> ok\n"), Outcome::Reply("=> ok".into()));
        assert_eq!(
            reply("Meeting\nStandup\n"),
            Outcome::Reply("Meeting\nStandup".into())
        );
    }

    #[test]
    fn failures_printed_with_exit_zero_are_failures() {
        assert_eq!(
            reply(
                "Command line interface is not enabled. Please turn it on in Settings > General > Advanced.\n"
            ),
            Outcome::Failed(ObsidianError::CliOff)
        );
        let work = VaultName::new("Work").unwrap();
        assert_eq!(
            classify(Some(0), "Vault not found.\n", "", Some(&work)),
            Outcome::Failed(ObsidianError::VaultMissing("Work".into()))
        );
        assert_eq!(
            reply("Error: File \"calendar/meetings/nope.md\" not found.\n"),
            Outcome::Failed(ObsidianError::Refused(
                "File \"calendar/meetings/nope.md\" not found.".into()
            ))
        );
    }

    #[test]
    fn the_extra_line_break_from_obsidian_exe_is_dropped() {
        // Obsidian.exe on Windows, recorded on 1.15.1.
        assert_eq!(reply("\r\n=> codex\n"), Outcome::Reply("=> codex".into()));
        assert_eq!(
            reply("\r\nVault not found.\n"),
            Outcome::Failed(ObsidianError::VaultMissing(String::new()))
        );
    }

    #[test]
    fn the_startup_race_is_told_apart_from_a_refusal() {
        assert_eq!(
            reply("Error: Command \"files\" not found. Did you mean: links, bases?\n"),
            Outcome::Starting
        );
    }

    #[test]
    fn obsidian_not_running_is_exit_one_with_stderr() {
        assert_eq!(
            classify(
                Some(1),
                "",
                "The CLI is unable to find Obsidian. Please make sure Obsidian is running and try again.\n",
                None
            ),
            Outcome::Failed(ObsidianError::NotRunning)
        );
        assert_eq!(
            classify(Some(127), "", "obsidian: command not found", None),
            Outcome::Failed(ObsidianError::NotInstalled)
        );
    }

    #[test]
    fn versions_compare_against_the_minimum() {
        assert_eq!(parse_version("1.15.1 (installer 1.14.5)"), Some((1, 15, 1)));
        assert!(parse_version("1.14.5").unwrap() < MIN_VERSION);
        assert_eq!(parse_version("weird"), None);
    }

    #[test]
    fn the_loader_carries_no_backslash_even_for_windows_paths() {
        let loader = Loader::new(
            Path::new(r"C:\Users\ada\AppData\Local\Monday\obsidian\note.js"),
            Path::new("/tmp/monday/obsidian/payload-1.json"),
        )
        .unwrap();
        assert!(!loader.0.contains('\\'));
        assert!(
            loader
                .0
                .contains("'C:/Users/ada/AppData/Local/Monday/obsidian/note.js'")
        );
        assert!(Loader::new(Path::new("/tmp/it's/note.js"), Path::new("/tmp/p.json")).is_err());
    }
}
