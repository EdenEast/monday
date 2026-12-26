//! Runs host programs: the `claude`, `codex`, and `agy` providers, `obsidian`,
//! and desktop helper tools (`xdg-open`, clipboard, and key-press tools).

use std::ffi::OsStr;
use std::fmt;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// What a finished program printed.
pub(crate) struct Output {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug)]
pub(crate) enum RunError {
    /// The program is not installed, or not on the PATH.
    NotFound,
    Spawn(io::Error),
    Wait(io::Error),
    /// It ran past its time and was stopped.
    TimedOut(Duration),
    /// `stop` was set and it was stopped.
    Stopped,
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => write!(f, "the command was not found"),
            Self::Spawn(error) => write!(f, "could not start it: {error}"),
            Self::Wait(error) => write!(f, "could not wait for it: {error}"),
            Self::TimedOut(after) => write!(f, "it took longer than {} seconds", after.as_secs()),
            Self::Stopped => write!(f, "it was stopped"),
        }
    }
}

/// A command for `program`, which is looked for on the PATH.
///
/// On Linux inside an `AppImage`, strips the `AppImage`'s bundled library and
/// runtime paths so host programs (such as `codex`, `claude`, `xdg-open`, and
/// Wayland tools) link against the host system instead of the `AppImage`'s
/// bundled libraries.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        let mut command = Command::new(program);
        #[cfg(target_os = "macos")]
        command.env("PATH", macos::search_path());
        #[cfg(target_os = "linux")]
        linux::scrub_appimage(&mut command);
        command
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    Command::new(program)
}

/// Runs `program` with `args`, writing `input` to its stdin, in `folder`
/// (or the current folder). Stops it when `stop` is set or it runs past
/// `timeout`. No shell is involved, so arguments reach it as given.
pub(crate) fn run(
    program: impl AsRef<OsStr>,
    args: &[impl AsRef<OsStr>],
    input: Option<&str>,
    folder: Option<&Path>,
    timeout: Duration,
    stop: &AtomicBool,
) -> Result<Output, RunError> {
    let mut command = command(program);
    command
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(folder) = folder {
        command.current_dir(folder);
    }
    #[cfg(windows)]
    {
        // The desktop app has no console, so without this each run would
        // flash a console window.
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command.spawn().map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            RunError::NotFound
        } else {
            RunError::Spawn(error)
        }
    })?;
    // Write and read on their own threads, so a full pipe on one side
    // cannot stall the other.
    let writer = child.stdin.take().zip(input).map(|(mut stdin, input)| {
        let input = input.to_owned();
        thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        })
    });
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_end(&mut bytes);
            }
            String::from_utf8_lossy(&bytes).into_owned()
        })
    };
    let stdout = read(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let stderr = read(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let status = wait(&mut child, timeout, stop)?;
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    Ok(Output {
        status,
        stdout: stdout.join().unwrap_or_default(),
        stderr: stderr.join().unwrap_or_default(),
    })
}

/// Waits for `child`, and stops it when `stop` is set or it runs past
/// `timeout`.
fn wait(child: &mut Child, timeout: Duration, stop: &AtomicBool) -> Result<ExitStatus, RunError> {
    let deadline = Instant::now() + timeout;
    let mut pause = Duration::from_millis(2);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {}
            Err(error) => return Err(RunError::Wait(error)),
        }
        let stopped = stop.load(Ordering::Relaxed);
        if stopped || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if stopped {
                RunError::Stopped
            } else {
                RunError::TimedOut(timeout)
            });
        }
        // Short at first, so a 10 ms command is not held for 100 ms.
        thread::sleep(pause);
        pause = (pause * 2).min(Duration::from_millis(100));
    }
}

/// An app opened from the Finder or the Dock gets a PATH with little more than
/// `/usr/bin`, not the one the user's shell sets up. Programs from Homebrew,
/// npm or an installer are not on it.
#[cfg(target_os = "macos")]
mod macos {
    use std::io::IsTerminal;
    use std::sync::OnceLock;

    use super::{AtomicBool, Command, Duration, Stdio, joined, wait};

    /// Long enough for a slow shell setup.
    const SHELL_TIMEOUT: Duration = Duration::from_secs(5);

    /// The PATH to run programs with, worked out once.
    pub(super) fn search_path() -> &'static str {
        static PATH: OnceLock<String> = OnceLock::new();
        PATH.get_or_init(|| {
            let own = std::env::var("PATH").unwrap_or_default();
            // Started from a terminal, it has the shell's PATH already.
            if std::io::stderr().is_terminal() {
                return own;
            }
            let shell = shell_path().unwrap_or_else(|| {
                log::warn!("the login shell did not give its PATH");
                String::new()
            });
            let home = std::env::home_dir()
                .map_or_default(|home| home.join(".local/bin").display().to_string());
            joined(&[&shell, &own, "/opt/homebrew/bin:/usr/local/bin", &home])
        })
    }

    /// What the user's shell has as its PATH in a terminal. It goes through a
    /// file, as a shell's setup may print things, or leave programs running
    /// that keep its output open.
    fn shell_path() -> Option<String> {
        let file = std::env::temp_dir().join(format!("stenna-path-{}", std::process::id()));
        let shell = std::env::var_os("SHELL").unwrap_or_else(|| "/bin/zsh".into());
        let mut child = Command::new(shell)
            .args(["-l", "-i", "-c"])
            .arg("/usr/bin/printenv PATH > \"$STENNA_PATH_FILE\"")
            .env("STENNA_PATH_FILE", &file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let ended = wait(&mut child, SHELL_TIMEOUT, &AtomicBool::new(false));
        let path = std::fs::read_to_string(&file);
        let _ = std::fs::remove_file(&file);
        ended.ok()?;
        path.ok().filter(|path| !path.trim().is_empty())
    }
}

/// Inside an `AppImage`, `AppRun` injects bundled library and runtime paths into
/// the environment. Host programs Stenna spawns must not inherit them, or they
/// can fail to load mismatched host/bundled shared libraries (for example
/// OpenSSL on newer Linux distributions).
#[cfg(target_os = "linux")]
mod linux {
    use std::ffi::{OsStr, OsString};
    use std::path::Path;
    use std::process::Command;

    // Tauri's linuxdeploy-plugin-gtk hook also forces `GTK_THEME`.
    const APPIMAGE_VARS: &[&str] = &["APPDIR", "APPIMAGE", "ARGV0", "OWD", "GTK_THEME"];

    const PATH_LIST_VARS: &[&str] = &[
        "LD_LIBRARY_PATH",
        "PATH",
        "XDG_DATA_DIRS",
        "XDG_CONFIG_DIRS",
        "QT_PLUGIN_PATH",
        "GTK_PATH",
        "GSETTINGS_SCHEMA_DIR",
        "GI_TYPELIB_PATH",
        "PYTHONPATH",
        "PERLLIB",
        "GST_PLUGIN_PATH",
        "GST_PLUGIN_PATH_1_0",
        "GST_PLUGIN_SYSTEM_PATH",
        "GST_PLUGIN_SYSTEM_PATH_1_0",
        "GIO_EXTRA_MODULES",
    ];

    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum EnvEdit {
        Remove(OsString),
        Set(OsString, OsString),
    }

    pub(super) fn scrub_appimage(command: &mut Command) {
        let Some(appdir) = std::env::var_os("APPDIR").filter(|value| !value.is_empty()) else {
            return;
        };
        for edit in plan_scrub(Path::new(&appdir), std::env::vars_os()) {
            match edit {
                EnvEdit::Remove(key) => {
                    command.env_remove(key);
                }
                EnvEdit::Set(key, value) => {
                    command.env(key, value);
                }
            }
        }
    }

    pub(super) fn plan_scrub(
        appdir: &Path,
        vars: impl IntoIterator<Item = (OsString, OsString)>,
    ) -> Vec<EnvEdit> {
        if !appdir.is_absolute() || appdir.parent().is_none() {
            return Vec::new();
        }
        let mut edits = Vec::new();
        for (key, value) in vars {
            let key_str = key.to_str();
            if key_str.is_some_and(|name| APPIMAGE_VARS.contains(&name)) {
                edits.push(EnvEdit::Remove(key));
                continue;
            }
            if key_str.is_some_and(|name| PATH_LIST_VARS.contains(&name)) {
                if let Some(edit) = scrub_path_list(&key, &value, appdir) {
                    edits.push(edit);
                }
                continue;
            }
            if Path::new(&value).starts_with(appdir) {
                edits.push(EnvEdit::Remove(key));
            }
        }
        edits
    }

    fn scrub_path_list(key: &OsStr, value: &OsStr, appdir: &Path) -> Option<EnvEdit> {
        let mut kept = Vec::new();
        let mut changed = false;
        for entry in std::env::split_paths(value) {
            if entry.starts_with(appdir) {
                changed = true;
            } else if !entry.as_os_str().is_empty() {
                kept.push(entry);
            }
        }
        if !changed {
            return None;
        }
        if kept.is_empty() {
            Some(EnvEdit::Remove(key.to_os_string()))
        } else {
            std::env::join_paths(kept)
                .ok()
                .map(|joined| EnvEdit::Set(key.to_os_string(), joined))
        }
    }
}

/// The folders of several PATHs as one, each folder once, where it is first.
#[cfg(any(target_os = "macos", test))]
fn joined(paths: &[&str]) -> String {
    let mut folders: Vec<&str> = Vec::new();
    for folder in paths.iter().flat_map(|path| path.trim().split(':')) {
        if !folder.is_empty() && !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    folders.join(":")
}

#[cfg(test)]
mod tests {
    use super::joined;

    #[test]
    fn joins_paths_in_order_without_repeats() {
        assert_eq!(
            joined(&["/opt/bin:/usr/bin\n", "/usr/bin:/bin", "", "/opt/bin:/late"]),
            "/opt/bin:/usr/bin:/bin:/late"
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn scrubs_appimage_paths_and_runtime_vars_while_keeping_host_env() {
        use std::ffi::OsString;
        use std::path::Path;

        use super::linux::{EnvEdit, plan_scrub};

        let appdir = Path::new("/tmp/.mount_Stenna123");
        let vars = [
            ("APPDIR", "/tmp/.mount_Stenna123"),
            ("APPIMAGE", "/home/user/Applications/Stenna.AppImage"),
            ("LD_LIBRARY_PATH", "/tmp/.mount_Stenna123/usr/lib"),
            (
                "PATH",
                "/tmp/.mount_Stenna123/usr/bin:/usr/local/bin:/usr/bin",
            ),
            (
                "XDG_DATA_DIRS",
                "/tmp/.mount_Stenna123/usr/share:/usr/share:/tmp/.mount_Stenna1234/share",
            ),
            ("PYTHONHOME", "/tmp/.mount_Stenna123/usr"),
            (
                "GIO_MODULE_DIR",
                "/tmp/.mount_Stenna123/usr/lib/gio/modules",
            ),
            (
                "GSETTINGS_SCHEMA_DIR",
                "/tmp/.mount_Stenna123/usr/share/glib-2.0/schemas:/usr/share/glib-2.0/schemas",
            ),
            (
                "GDK_PIXBUF_MODULE_FILE",
                "/tmp/.mount_Stenna123/usr/lib/gdk-pixbuf/loaders.cache",
            ),
            ("GTK_THEME", "Adwaita:dark"),
            ("WAYLAND_DISPLAY", "wayland-0"),
            ("HOME", "/home/user"),
        ]
        .into_iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));

        let edits = plan_scrub(appdir, vars);
        assert_eq!(
            edits,
            vec![
                EnvEdit::Remove("APPDIR".into()),
                EnvEdit::Remove("APPIMAGE".into()),
                EnvEdit::Remove("LD_LIBRARY_PATH".into()),
                EnvEdit::Set("PATH".into(), "/usr/local/bin:/usr/bin".into()),
                EnvEdit::Set(
                    "XDG_DATA_DIRS".into(),
                    "/usr/share:/tmp/.mount_Stenna1234/share".into()
                ),
                EnvEdit::Remove("PYTHONHOME".into()),
                EnvEdit::Remove("GIO_MODULE_DIR".into()),
                EnvEdit::Set(
                    "GSETTINGS_SCHEMA_DIR".into(),
                    "/usr/share/glib-2.0/schemas".into()
                ),
                EnvEdit::Remove("GDK_PIXBUF_MODULE_FILE".into()),
                EnvEdit::Remove("GTK_THEME".into()),
            ]
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn refuses_to_scrub_root_appdir() {
        use std::ffi::OsString;
        use std::path::Path;

        use super::linux::plan_scrub;

        let vars = [("PATH", "/usr/bin")]
            .into_iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        assert!(plan_scrub(Path::new("/"), vars).is_empty());
    }
}
