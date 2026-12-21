//! Monday updates itself from GitHub Releases (ARCHITECTURE D28).
//!
//! Only an installed copy can update: the Windows installer's, or the
//! `AppImage`. Once a day, unless the user turns it off, Rust fetches
//! `latest.json` from the newest release. A newer version shows a banner.
//! The user's "Update" downloads it and checks its signature. Then, if
//! nothing is recording or busy, Monday installs it and restarts. Otherwise
//! it waits, ready, for the user to restart.
//!
//! The page never touches the network: it renders [`UpdateStatus`] and asks
//! through commands.

use serde::Serialize;
#[cfg(test)]
use ts_rs::TS;

use crate::look::Look;
use crate::state::AppState;

/// Where this copy's releases are, for when an update cannot install.
pub const RELEASES_URL: &str = "https://github.com/EdenEast/monday/releases/latest";

/// This copy's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Where this session's update stands. Lives in [`AppState`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateState {
    pub status: UpdateStatus,
    /// The version whose banner the user put off with "Later".
    pub dismissed: Option<String>,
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
    /// Starts a check, unless one is under way or an update is already
    /// found. Says whether it started.
    pub fn begin_check(&mut self) -> bool {
        match self.status {
            UpdateStatus::Unchecked | UpdateStatus::UpToDate | UpdateStatus::CheckFailed { .. } => {
                self.status = UpdateStatus::Checking;
                true
            }
            _ => false,
        }
    }

    /// The outcome of a check: the newer version, if there is one. A failed
    /// automatic check is only logged.
    pub fn checked(&mut self, found: Result<Option<String>, String>, manual: bool) {
        self.status = match found {
            Ok(Some(version)) => UpdateStatus::Available { version },
            Ok(None) => UpdateStatus::UpToDate,
            Err(error) if manual => UpdateStatus::CheckFailed { error },
            Err(_) => UpdateStatus::Unchecked,
        };
    }

    /// Starts downloading the update found. Returns its version.
    pub fn begin_download(&mut self) -> Option<String> {
        let (UpdateStatus::Available { version } | UpdateStatus::InstallFailed { version, .. }) =
            &self.status
        else {
            return None;
        };
        let version = version.clone();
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

    pub fn failed(&mut self, error: String) {
        if let UpdateStatus::Downloading { version, .. } | UpdateStatus::Ready { version } =
            &self.status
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

    /// Whether the window shows the update banner. A download the user
    /// started always shows.
    pub fn banner(&self) -> bool {
        match &self.status {
            UpdateStatus::Downloading { .. } => true,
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
            | UpdateStatus::InstallFailed { version, .. } => Some(version),
            _ => None,
        }
    }
}

/// Monday may restart: nothing is recording, dictating or busy, so no
/// meeting is cut short.
pub fn can_restart(state: &AppState) -> bool {
    !state.starting && state.look() == Look::Idle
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

    use super::{RELEASES_URL, can_restart, supported};
    use crate::shell::Shell;

    /// Lets startup finish, and the network come up after a login, first.
    const FIRST_CHECK: Duration = Duration::from_secs(60);
    const CHECK_EVERY: Duration = Duration::from_hours(24);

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
            log::info!("this copy of Monday is not installed, so it does not update itself");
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
                log::info!("Monday {} is available", update.version);
                let version = update.version.clone();
                app.state::<Updates>()
                    .found(|found| *found = Some(Found { update, file: None }));
                Ok(Some(version))
            }
            Ok(None) => {
                log::info!("Monday is up to date");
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
    /// queued speech is transcribed.
    fn updater(app: &AppHandle) -> Result<tauri_plugin_updater::Updater, String> {
        let handle = app.clone();
        app.updater_builder()
            .on_before_exit(move || {
                if let Some(shell) = handle.try_state::<Shell>() {
                    shell.shutdown();
                }
            })
            .build()
            .map_err(|error| error.to_string())
    }

    /// "Update" or "Restart": downloads the update found, then installs it
    /// and restarts if Monday is idle. Never waits.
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
            return;
        };
        log::info!("downloading Monday {version}");
        let mut received = 0u64;
        // The window is told only when the percentage changes.
        let mut shown = None;
        let downloaded = tauri::async_runtime::block_on(update.download(
            |chunk, total| {
                received += chunk as u64;
                if let Some(total) = total.filter(|total| *total > 0) {
                    let percent = u8::try_from(received.saturating_mul(100) / total).unwrap_or(100);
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
                finish(app);
            }
            Err(error) => {
                log::warn!("could not download Monday {version}: {error}");
                shell.change(|state| {
                    state
                        .update
                        .failed(format!("Could not download it: {error}"));
                });
            }
        }
    }

    /// Installs the downloaded update and restarts, on the main thread,
    /// where the engine stops. Waits, ready, while Monday records or is busy.
    fn finish(app: &AppHandle) {
        let handle = app.clone();
        let queued = app.run_on_main_thread(move || {
            let app = handle;
            let shell = app.state::<Shell>();
            if !shell.read(can_restart) {
                log::info!("the update waits until Monday is idle");
                return;
            }
            // Taken: after a failed install, "Update" downloads it again.
            let Some((update, file)) = app.state::<Updates>().found(|found| {
                found
                    .as_mut()
                    .and_then(|f| Some((f.update.clone(), f.file.take()?)))
            }) else {
                return;
            };
            log::info!("installing Monday {}", update.version);
            // Windows exits here, and its installer starts the new version.
            match update.install(file) {
                Ok(()) => app.request_restart(),
                Err(error) => {
                    log::error!("could not install Monday {}: {error}", update.version);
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
        if let Err(error) = queued {
            log::error!("the main thread is gone: {error}");
        }
    }

    /// Opens the releases page in the browser, to download by hand.
    pub fn open_releases() -> std::io::Result<()> {
        let opener = if cfg!(windows) {
            "explorer"
        } else {
            "xdg-open"
        };
        let mut child = std::process::Command::new(opener)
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
    fn no_second_check_runs_while_one_is_found_or_under_way() {
        let mut update = UpdateState::default();
        assert!(update.begin_check());
        assert!(!update.begin_check());
        update.checked(Ok(Some("0.2.0".into())), false);
        assert!(!update.begin_check());
    }

    #[test]
    fn later_hides_the_banner_until_the_download_or_a_new_version() {
        let mut update = found("0.2.0");
        assert!(update.banner());
        update.dismiss();
        assert!(!update.banner());

        assert_eq!(update.begin_download().as_deref(), Some("0.2.0"));
        assert!(update.banner(), "a download the user started always shows");

        let mut newer = found("0.3.0");
        newer.dismissed = Some("0.2.0".into());
        assert!(newer.banner());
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
