//! Stenna updates itself from GitHub Releases (ARCHITECTURE D28).
//!
//! Only an installed copy can update: the Windows installer's, or the
//! `AppImage`. Once a day, unless the user turns it off, Rust fetches
//! `latest.json` from the newest release. A newer version shows a banner.
//! The user's "Update" downloads it and checks its signature. It then waits,
//! ready, until the user chooses "Restart now", which works only while
//! nothing records or is busy.
//!
//! The page never touches the network: it renders [`UpdateStatus`] and asks
//! through commands.

use serde::Serialize;
#[cfg(test)]
use ts_rs::TS;

#[cfg(desktop)]
use crate::state::AppState;

/// Where this copy's releases are, for when an update cannot install.
pub const RELEASES_URL: &str = "https://github.com/EdenEast/stenna/releases/latest";

/// This copy's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where this session's update stands. Lives in [`AppState`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateState {
    pub status: UpdateStatus,
    /// The version whose banner the user put off with "Later".
    pub dismissed: Option<String>,
    /// The version the last successful check found, kept while a later
    /// check runs so a failed one does not lose it.
    found: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
#[cfg_attr(test, ts(export, export_to = "../../src/bindings.ts"))]
pub enum UpdateStatus {
    /// Not checked this session, or an automatic check failed.
    #[default]
    Unchecked,
    Checking,
    UpToDate,
    Available {
        version: String,
    },
    Downloading {
        version: String,
        /// `null` while the size is unknown.
        percent: Option<u8>,
    },
    /// Downloaded and its signature checked. Installs when the user
    /// restarts, once nothing is recording or busy.
    Ready {
        version: String,
    },
    /// Installing, then restarting. No recording or dictation starts.
    Installing {
        version: String,
    },
    /// A check the user asked for failed. Shown in Settings only.
    CheckFailed {
        error: String,
    },
    /// Downloading or installing failed.
    InstallFailed {
        version: String,
        error: String,
    },
}

impl UpdateState {
    /// Starts a check, unless one, a download or an install is under way.
    /// A found update is checked again, so a newer one replaces it. Says
    /// whether it started.
    pub fn begin_check(&mut self) -> bool {
        match self.status {
            UpdateStatus::Unchecked
            | UpdateStatus::UpToDate
            | UpdateStatus::CheckFailed { .. }
            | UpdateStatus::Available { .. }
            | UpdateStatus::InstallFailed { .. } => {
                self.status = UpdateStatus::Checking;
                true
            }
            _ => false,
        }
    }

    /// The outcome of a check: the newer version, if there is one. When a
    /// check fails, an update found before is still offered. Otherwise a
    /// failed automatic check is only logged.
    pub fn checked(&mut self, found: Result<Option<String>, String>, manual: bool) {
        self.status = match found {
            Ok(Some(version)) => {
                self.found = Some(version.clone());
                UpdateStatus::Available { version }
            }
            Ok(None) => {
                self.found = None;
                UpdateStatus::UpToDate
            }
            Err(_) if self.found.is_some() => UpdateStatus::Available {
                version: self.found.clone().unwrap_or_default(),
            },
            Err(error) if manual => UpdateStatus::CheckFailed { error },
            Err(_) => UpdateStatus::Unchecked,
        };
    }

    /// Starts downloading the update found. Returns its version. The user
    /// asked for it, so a "Later" on it no longer hides it.
    pub fn begin_download(&mut self) -> Option<String> {
        let (UpdateStatus::Available { version } | UpdateStatus::InstallFailed { version, .. }) =
            &self.status
        else {
            return None;
        };
        let version = version.clone();
        self.dismissed = None;
        self.status = UpdateStatus::Downloading {
            version: version.clone(),
            percent: None,
        };
        Some(version)
    }

    pub fn progress(&mut self, now: u8) {
        if let UpdateStatus::Downloading { percent, .. } = &mut self.status {
            *percent = Some(now);
        }
    }

    pub fn downloaded(&mut self) {
        if let UpdateStatus::Downloading { version, .. } = &self.status {
            self.status = UpdateStatus::Ready {
                version: version.clone(),
            };
        }
    }

    /// Starts installing the downloaded update. Returns its version. Use
    /// [`AppState::begin_install`], which first checks that Stenna may
    /// restart.
    pub(crate) fn begin_install(&mut self) -> Option<String> {
        let UpdateStatus::Ready { version } = &self.status else {
            return None;
        };
        let version = version.clone();
        self.status = UpdateStatus::Installing {
            version: version.clone(),
        };
        Some(version)
    }

    pub fn is_installing(&self) -> bool {
        matches!(self.status, UpdateStatus::Installing { .. })
    }

    pub fn failed(&mut self, error: String) {
        if let UpdateStatus::Downloading { version, .. }
        | UpdateStatus::Ready { version }
        | UpdateStatus::Installing { version } = &self.status
        {
            self.status = UpdateStatus::InstallFailed {
                version: version.clone(),
                error,
            };
        }
    }

    /// "Later": hides the banner until another version turns up.
    pub fn dismiss(&mut self) {
        self.dismissed = self.version().map(str::to_owned);
    }

    /// Whether the window shows the update banner. A download or install
    /// under way always shows.
    pub fn banner(&self) -> bool {
        match &self.status {
            UpdateStatus::Downloading { .. } | UpdateStatus::Installing { .. } => true,
            UpdateStatus::Available { version }
            | UpdateStatus::Ready { version }
            | UpdateStatus::InstallFailed { version, .. } => {
                self.dismissed.as_ref() != Some(version)
            }
            _ => false,
        }
    }

    fn version(&self) -> Option<&str> {
        match &self.status {
            UpdateStatus::Available { version }
            | UpdateStatus::Downloading { version, .. }
            | UpdateStatus::Ready { version }
            | UpdateStatus::Installing { version }
            | UpdateStatus::InstallFailed { version, .. } => Some(version),
            _ => None,
        }
    }
}

/// Whether this copy can replace itself: the Windows installer's or the
/// `AppImage`. The bundler writes which it is into the program. A copy built
/// with `just run`, or a `.deb`, says so too and never checks.
#[cfg(desktop)]
pub fn supported() -> bool {
    use tauri::utils::config::BundleType;
    matches!(
        tauri::utils::platform::bundle_type(),
        Some(BundleType::Nsis | BundleType::AppImage)
    )
}

#[cfg(mobile)]
pub fn supported() -> bool {
    false
}

#[cfg(desktop)]
pub use desktop::{check_now, install, open_releases, start};

#[cfg(desktop)]
mod desktop {
    use std::sync::{Mutex, PoisonError};
    use std::thread;
    use std::time::Duration;

    use tauri::{AppHandle, Manager};
    use tauri_plugin_updater::{Update, UpdaterExt};

    use super::{AppState, RELEASES_URL, supported};
    use crate::shell::Shell;

    /// Lets startup finish, and the network come up after a login, first.
    const FIRST_CHECK: Duration = Duration::from_secs(60);
    const CHECK_EVERY: Duration = Duration::from_hours(24);
    /// A stalled connection fails, rather than leaving Stenna checking or
    /// downloading for good. A slow download that keeps arriving goes on.
    const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
    const READ_TIMEOUT: Duration = Duration::from_secs(60);

    /// The update the last check found, and its file once downloaded.
    #[derive(Default)]
    struct Updates(Mutex<Option<Found>>);

    struct Found {
        update: Update,
        file: Option<Vec<u8>>,
    }

    impl Updates {
        fn found<T>(&self, f: impl FnOnce(&mut Option<Found>) -> T) -> T {
            f(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
        }
    }

    /// Checks soon after startup and then daily, while the setting is on.
    pub fn start(app: &AppHandle) {
        app.manage(Updates::default());
        if !supported() {
            log::info!("this copy of Stenna is not installed, so it does not update itself");
            return;
        }
        let app = app.clone();
        let spawned = thread::Builder::new()
            .name("updates".into())
            .spawn(move || {
                thread::sleep(FIRST_CHECK);
                loop {
                    if app
                        .state::<Shell>()
                        .read(|state| state.settings.check_updates)
                    {
                        check(&app, false);
                    }
                    thread::sleep(CHECK_EVERY);
                }
            });
        if let Err(error) = spawned {
            log::error!("could not start checking for updates: {error}");
        }
    }

    /// "Check now", from Settings. Never waits.
    pub fn check_now(app: &AppHandle) {
        if !supported() {
            return;
        }
        let app = app.clone();
        if let Err(error) = thread::Builder::new()
            .name("update-check".into())
            .spawn(move || check(&app, true))
        {
            log::error!("could not check for updates: {error}");
        }
    }

    fn check(app: &AppHandle, manual: bool) {
        let shell = app.state::<Shell>();
        if !shell.change(|state| state.update.begin_check()) {
            return;
        }
        let found = updater(app).and_then(|updater| {
            tauri::async_runtime::block_on(updater.check()).map_err(|error| error.to_string())
        });
        let found = match found {
            Ok(Some(update)) => {
                log::info!("Stenna {} is available", update.version);
                let version = update.version.clone();
                app.state::<Updates>()
                    .found(|found| *found = Some(Found { update, file: None }));
                Ok(Some(version))
            }
            Ok(None) => {
                log::info!("Stenna is up to date");
                Ok(None)
            }
            Err(error) => {
                log::warn!("could not check for updates: {error}");
                Err(error)
            }
        };
        shell.change(|state| state.update.checked(found, manual));
    }

    /// The updater from `tauri.conf.json`. On Windows, installing exits the
    /// app at once to run the installer, so the engine stops first and any
    /// queued speech is transcribed. This hook replaces the plugin's own,
    /// so it also does that one's cleanup: the tray icon goes and the
    /// window closes.
    fn updater(app: &AppHandle) -> Result<tauri_plugin_updater::Updater, String> {
        let handle = app.clone();
        app.updater_builder()
            .configure_client(|client| {
                client
                    .connect_timeout(CONNECT_TIMEOUT)
                    .read_timeout(READ_TIMEOUT)
            })
            .on_before_exit(move || {
                if let Some(shell) = handle.try_state::<Shell>() {
                    shell.shutdown();
                }
                handle.cleanup_before_exit();
            })
            .build()
            .map_err(|error| error.to_string())
    }

    /// "Update" downloads the update found. "Restart now" installs it and
    /// restarts, if Stenna is idle. Never waits.
    pub fn install(app: &AppHandle) {
        let shell = app.state::<Shell>();
        if shell.read(|state| matches!(state.update.status, super::UpdateStatus::Ready { .. })) {
            finish(app);
            return;
        }
        let Some(version) = shell.change(|state| state.update.begin_download()) else {
            return;
        };
        let app = app.clone();
        let spawned = thread::Builder::new()
            .name("update-download".into())
            .spawn(move || download(&app, &version));
        if let Err(error) = spawned {
            shell.change(|state| state.update.failed(error.to_string()));
        }
    }

    fn download(app: &AppHandle, version: &str) {
        let shell = app.state::<Shell>();
        let updates = app.state::<Updates>();
        let Some(update) = updates.found(|found| found.as_ref().map(|f| f.update.clone())) else {
            shell.change(|state| state.update.failed("Check for updates again.".into()));
            return;
        };
        log::info!("downloading Stenna {version}");
        let mut received = 0u64;
        // The window is told only when the percentage changes.
        let mut shown = None;
        let downloaded = tauri::async_runtime::block_on(update.download(
            |chunk, total| {
                received += chunk as u64;
                if let Some(total) = total.filter(|total| *total > 0) {
                    let percent = u8::try_from((received.saturating_mul(100) / total).min(100))
                        .unwrap_or(100);
                    if shown != Some(percent) {
                        shown = Some(percent);
                        shell.change(|state| state.update.progress(percent));
                    }
                }
            },
            || {},
        ));
        match downloaded {
            Ok(file) => {
                updates.found(|found| {
                    if let Some(found) = found {
                        found.file = Some(file);
                    }
                });
                shell.change(|state| state.update.downloaded());
            }
            Err(error) => {
                log::warn!("could not download Stenna {version}: {error}");
                shell.change(|state| {
                    state
                        .update
                        .failed(format!("Could not download it: {error}"));
                });
            }
        }
    }

    /// Installs the downloaded update and restarts, off the main thread so
    /// the window stays live while the file is written. Claiming the
    /// install first keeps any recording from starting meanwhile.
    fn finish(app: &AppHandle) {
        let shell = app.state::<Shell>();
        if shell.change(AppState::begin_install).is_none() {
            return;
        }
        // Taken: after a failed install, "Update" downloads it again.
        let taken = app.state::<Updates>().found(|found| {
            found
                .as_mut()
                .and_then(|f| Some((f.update.clone(), f.file.take()?)))
        });
        let Some((update, file)) = taken else {
            shell.change(|state| state.update.failed("Download it again.".into()));
            return;
        };
        let app = app.clone();
        let spawned = thread::Builder::new()
            .name("update-install".into())
            .spawn(move || {
                log::info!("installing Stenna {}", update.version);
                // Windows exits here, and its installer starts the new version.
                match update.install(file) {
                    Ok(()) => app.request_restart(),
                    Err(error) => {
                        log::error!("could not install Stenna {}: {error}", update.version);
                        let shell = app.state::<Shell>();
                        shell.change(|state| {
                            state
                                .update
                                .failed(format!("Could not install it: {error}"));
                        });
                        // The engine may have stopped for the installer.
                        if shell.is_shut_down() {
                            app.request_restart();
                        }
                    }
                }
            });
        if let Err(error) = spawned {
            shell.change(|state| state.update.failed(error.to_string()));
        }
    }

    /// Opens the releases page in the browser, to download by hand.
    pub fn open_releases() -> std::io::Result<()> {
        let opener = if cfg!(windows) {
            "explorer"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let mut child = stenna_core::process::command(opener)
            .arg(RELEASES_URL)
            .spawn()?;
        thread::Builder::new()
            .name("browser".into())
            .spawn(move || drop(child.wait()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(version: &str) -> UpdateState {
        let mut update = UpdateState::default();
        assert!(update.begin_check());
        update.checked(Ok(Some(version.into())), false);
        update
    }

    #[test]
    fn a_failed_automatic_check_stays_quiet_and_a_manual_one_says_why() {
        let mut update = UpdateState::default();
        update.begin_check();
        update.checked(Err("offline".into()), false);
        assert_eq!(update.status, UpdateStatus::Unchecked);
        assert!(!update.banner());

        update.begin_check();
        update.checked(Err("offline".into()), true);
        assert_eq!(
            update.status,
            UpdateStatus::CheckFailed {
                error: "offline".into()
            }
        );
        assert!(
            !update.banner(),
            "a failed check shows in Settings, not as a banner"
        );
    }

    #[test]
    fn no_check_runs_during_another_a_download_or_an_install() {
        let mut update = UpdateState::default();
        assert!(update.begin_check());
        assert!(!update.begin_check());
        update.checked(Ok(Some("0.2.0".into())), false);
        update.begin_download();
        assert!(!update.begin_check());
        update.downloaded();
        assert!(!update.begin_check());
        update.begin_install();
        assert!(!update.begin_check());
    }

    #[test]
    fn later_hides_the_banner_until_a_newer_version_turns_up() {
        let mut update = found("0.2.0");
        assert!(update.banner());
        update.dismiss();
        assert!(!update.banner());

        // The next daily check finds the same version, then a newer one.
        assert!(update.begin_check());
        update.checked(Ok(Some("0.2.0".into())), false);
        assert!(!update.banner());
        assert!(update.begin_check());
        update.checked(Ok(Some("0.3.0".into())), false);
        assert!(update.banner());
    }

    #[test]
    fn a_failed_check_keeps_the_update_found_before() {
        let mut update = found("0.2.0");
        assert!(update.begin_check());
        update.checked(Err("offline".into()), true);
        assert_eq!(
            update.status,
            UpdateStatus::Available {
                version: "0.2.0".into()
            }
        );
    }

    #[test]
    fn an_update_put_off_then_downloaded_shows_until_it_installs() {
        let mut update = found("0.2.0");
        update.dismiss();
        assert_eq!(update.begin_download().as_deref(), Some("0.2.0"));
        assert!(update.banner(), "a download the user started always shows");
        update.downloaded();
        assert!(update.banner(), "it waits for \"Restart now\"");
        assert_eq!(update.begin_install().as_deref(), Some("0.2.0"));
        assert!(update.is_installing());
        assert!(update.banner());
        update.failed("read-only".into());
        assert!(update.banner(), "the failure shows");
    }

    #[test]
    fn a_download_becomes_ready_or_fails_and_can_be_tried_again() {
        let mut update = found("0.2.0");
        update.begin_download();
        update.progress(40);
        assert_eq!(
            update.status,
            UpdateStatus::Downloading {
                version: "0.2.0".into(),
                percent: Some(40)
            }
        );
        update.downloaded();
        assert_eq!(
            update.status,
            UpdateStatus::Ready {
                version: "0.2.0".into()
            }
        );

        update.begin_install();
        update.failed("read-only".into());
        assert_eq!(
            update.status,
            UpdateStatus::InstallFailed {
                version: "0.2.0".into(),
                error: "read-only".into()
            }
        );
        assert_eq!(update.begin_download().as_deref(), Some("0.2.0"));
    }
}
