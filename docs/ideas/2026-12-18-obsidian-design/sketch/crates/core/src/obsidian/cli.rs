//! The only code that runs `obsidian` and reads its replies.
//!
//! Wire facts (spike 2026-12-18), all hidden here:
//! - `vault=` must be argv[1]; anywhere else it is silently ignored.
//! - Exit codes: 127/NotFound = not installed; 1 + stderr "unable to find
//!   Obsidian" = not running; 0 for EVERY other outcome, success or not.
//! - Failures on stdout: a first line starting `Error:`, `Vault not found.`,
//!   or `Command line interface is not enabled…`.
//! - For ~0.3 s after start, valid commands answer `Error: Command "x" not
//!   found`: retried once after 1 s.
//! - Every argument has `\n`/`\t` rewritten, and is capped at 128 KiB. So
//!   argv never carries content: [`Loader`] refuses backslashes by type.
//! - `search format=json` prints `No matches found.` (text) when empty.
//!
//! Nothing in this file is `pub` outside `obsidian`.

use std::path::Path;
use std::time::Duration;

use super::{ObsidianError, VaultName};

/// A CLI bound to one vault (or the active one). Building argv here is the
/// only way to call the CLI, so `vault=` first cannot be forgotten.
pub(super) struct Cli<'a> {
    program: &'a Path,
    vault: Option<&'a VaultName>,
}

/// A successful reply, already checked for every failure shape.
pub(super) struct Reply(pub String);

/// The `code=` argument for `eval`: a short loader that reads the script
/// and payload from temp files. Constructed only by [`Loader::new`], which
/// refuses backslashes and anything over 4 KiB, so the CLI's escape
/// rewriting and the argv cap cannot corrupt it.
pub(super) struct Loader(String);

impl Loader {
    /// `script` and `payload` are absolute paths; written with `/` separators
    /// (Node accepts them on Windows), so the loader has no backslashes.
    ///
    /// ```text
    /// const fs=require('fs');
    /// const m={exports:null};
    /// new Function('module','require',fs.readFileSync(SCRIPT,'utf8'))(m,require);
    /// return JSON.stringify(await m.exports(app, JSON.parse(fs.readFileSync(PAYLOAD,'utf8'))));
    /// ```
    pub(super) fn new(script: &Path, payload: &Path) -> Result<Self, ObsidianError> {
        todo!("format the loader; Internal error if it contains '\\\\' or exceeds 4 KiB")
    }
}

impl<'a> Cli<'a> {
    pub(super) fn new(program: &'a Path, vault: Option<&'a VaultName>) -> Self {
        Self { program, vault }
    }

    /// `version` → `TooOld` below 1.15.1, else the version string.
    /// Also the cheap "is Obsidian up?" probe used by the retry loop.
    pub(super) fn version(&self) -> Result<String, ObsidianError> {
        todo!("run(&[\"version\"]); parse semver-ish first line")
    }

    /// Name of the vault this CLI talks to. Without `vault=`, the active one.
    /// `eval` `return app.vault.getName()`; reply `=> <name>`.
    pub(super) fn vault_name(&self) -> Result<String, ObsidianError> {
        todo!()
    }

    /// `template:read name=<t> title=<title> resolve` → the template text with
    /// {{date}}/{{time}}/{{title}} filled in (spike: works). Used instead of
    /// `create template=`, so the first text can carry Monday's key.
    pub(super) fn template(&self, name: &str, title: &str) -> Result<String, ObsidianError> {
        todo!()
    }

    /// `templates` → one name per line. Empty output = no templates.
    pub(super) fn templates(&self) -> Result<Vec<String>, ObsidianError> {
        todo!()
    }

    /// Does a file exist at `path`? (`file path=<p>`; `Error: File … not
    /// found.` → false.) Checked before every `create`, because `create`
    /// silently writes `Name 1.md` instead of failing. (Monday creates notes
    /// in-app, exclusively, but checks first to pick a free name.)
    pub(super) fn exists(&self, path: &str) -> Result<bool, ObsidianError> {
        todo!()
    }

    /// `eval code=<loader>`; reply `=> <json>`. The JSON is note.js's
    /// result, deserialised by the caller.
    pub(super) fn eval(&self, loader: &Loader) -> Result<String, ObsidianError> {
        todo!()
    }

    /// `open path=<p>`; reply `Opened: <p>`.
    pub(super) fn open(&self, path: &str) -> Result<(), ObsidianError> {
        todo!()
    }

    /// argv = [`vault=<v>`?, args...]. Spawns through the shared process
    /// runner (`crate::process::run`, lifted from `notes/cli.rs`: no shell,
    /// CREATE_NO_WINDOW, 10 s deadline). Classifies, and retries once after
    /// 1 s on the startup race.
    fn run(&self, args: &[&str]) -> Result<Reply, ObsidianError> {
        // TODO:
        // let argv = self.vault.map(|v| format!("vault={}", v.0)).into_iter().chain(args)
        // for attempt in 0..2 {
        //     let out = process::run(self.program, &argv, Duration::from_secs(10))?;  // NotFound → NotInstalled
        //     match classify(out.status, &out.stdout, &out.stderr) {
        //         Err(Startup) if attempt == 0 => { sleep(1 s); continue }
        //         other => return other
        //     }
        // }
        todo!()
    }
}

/// Pure: exit status + streams → outcome. Unit-tested against the spike's
/// recorded replies (copy `logs/check-h*.txt` lines into the tests).
fn classify(code: Option<i32>, stdout: &str, stderr: &str) -> Result<Reply, Classified> {
    // TODO:
    // match code {
    //   Some(127) => NotInstalled
    //   Some(1) if stderr.contains("unable to find Obsidian") => NotRunning
    //   Some(0) => {
    //     let first = stdout.lines().next().unwrap_or("");
    //     if first.starts_with("Command line interface is not enabled") => CliOff
    //     if first == "Vault not found." => VaultMissing
    //     if first.starts_with("Error: Command \"") && first.contains("not found") => Startup
    //     if first.starts_with("Error:") => Refused(first)
    //     else Ok(Reply(stdout.trim_end_matches('\n')))
    //   }
    //   other => Refused(format!("obsidian exited with {other:?}: {stderr}"))
    // }
    todo!()
}

/// `classify`'s result before the retry decision.
enum Classified {
    Startup,
    Error(ObsidianError),
}

const RETRY_STARTUP_AFTER: Duration = Duration::from_secs(1);
