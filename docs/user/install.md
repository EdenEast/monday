# Install Stenna

The first Stenna release is for Windows and Linux (Wayland). macOS and the Android app are experimental and still in development.

Download Stenna from the [Releases page](https://github.com/EdenEast/stenna/releases/latest). You can also build it from this repository.

## Windows

### Download the installer

1. Download `Stenna_<version>_x64-setup.exe` from the [Releases page](https://github.com/EdenEast/stenna/releases/latest).
2. Run it. It installs for your user only, in `%LOCALAPPDATA%\Programs\Stenna`, and does not need administrator rights.

The installer is not signed yet, so Windows SmartScreen may warn you. Choose **More info**, then **Run anyway**.

Stenna needs 64-bit Windows.

### What you need to build it

- [Rust](https://rustup.rs). The repository pins the version, and `rustup` installs it for you.
- The Visual Studio C++ build tools (MSVC).
- [CMake](https://cmake.org/download/).
- [Node.js](https://nodejs.org) 22.12 or newer.
- [just](https://just.systems), a command runner.

Keep the checkout's path short, under about 95 characters. Some build files nest deep enough to pass Windows' 260-character path limit.

### Build the installer

From the repository root:

```sh
just installer
```

The first build takes a while. It compiles the speech engine and downloads the installer tools.

The installer is written to `target/release/bundle/nsis/Stenna_<version>_x64-setup.exe`. Run it to install Stenna, as with the downloaded installer.

### Or run it without installing

```sh
just run
```

This builds Stenna and starts it straight away.

## Linux

Linux support needs Wayland and PipeWire. X11 is not supported.

### Download the AppImage

The AppImage runs on 64-bit (x86_64) Linux with glibc 2.39 or newer. That means Ubuntu 24.04, Debian 13, Fedora 40, or newer.

1. Download `Stenna_<version>_amd64.AppImage` from the [Releases page](https://github.com/EdenEast/stenna/releases/latest).
2. Make it executable, then run it:

   ```sh
   chmod +x Stenna_*_amd64.AppImage
   ./Stenna_*_amd64.AppImage
   ```

Keep it in a folder you can write to, such as `~/Applications`, so it can update itself.

If it does not start, your system may lack FUSE. Install your distribution's `libfuse2` package, or run it with `--appimage-extract-and-run`.

On NixOS, use [Nix](#with-nix) instead.

### With Nix

If you use [Nix](https://nixos.org) with flakes, you can run Stenna without building it by hand:

```sh
nix run github:EdenEast/stenna
```

To keep it installed:

```sh
nix profile add github:EdenEast/stenna
```

On older versions of Nix, and on Lix, the command is `nix profile install`.

On NixOS or with Home Manager, add the repository as a flake input. Then add its `packages.<system>.default` to your packages, or use its overlay, which adds `stenna`.

The first build takes a while, since Stenna is built from source.

### What you need to build it yourself

- Rust, CMake, Node.js and just, as on Windows.
- pkg-config, PipeWire, ALSA, OpenSSL and clang.
- For the app window: WebKitGTK 4.1, GTK 3, gtk-layer-shell, libsoup 3 and libayatana-appindicator.

With Nix, the repository's flake provides all of these. With [direnv](https://direnv.net), allow the folder once and the tools load whenever you enter it:

```sh
direnv allow        # or: nix develop
```

### Build and run

```sh
just run
```

### Things to know on Linux

- **Tray icon.** Your desktop needs a tray host. GNOME needs an AppIndicator extension. Without a tray, run `stenna` again to open the window.
- **Shortcuts.** See [Shortcuts](shortcuts.md#linux) for how they work on each desktop.
- **Computer audio.** Stenna records what plays on the chosen output through PipeWire. Under plain ALSA it can only record the microphone.

## macOS (experimental)

macOS support is experimental and a work in progress. It is not supported yet, so expect problems.

There is no download for Macs yet. Build Stenna yourself.

### What you need

- A Mac with Apple silicon, on macOS 14.6 or newer.
- Xcode's command line tools: run `xcode-select --install`.
- Rust, CMake, Node.js and just. With [Homebrew](https://brew.sh): `brew install cmake node just rustup`.

### Build and run

From the repository root:

```sh
just run
```

This builds `Stenna.app` in `target/release/bundle/macos` and opens it.

### Things to know on a Mac

- **Permissions.** macOS asks for each one the first time Stenna needs it. They are in **System Settings → Privacy & Security**.
  - **Microphone**, for your voice.
  - **Screen & System Audio Recording**, for what others say in a call. If this is off, that track is silent, and Stenna cannot tell.
  - **Accessibility**, to paste dictation. See [Dictation on a Mac](dictation.md#on-a-mac).
- **After each build**, macOS may forget the Accessibility permission even though its switch is on. Remove Stenna from the list and add it again.
- **The app only runs on the Mac that built it.** It is not signed for other Macs.

## Android (experimental)

The Android app is a work in progress. It records in-person meetings with the phone's microphone.

On first launch it asks for the microphone and notifications. A notification shows while it records or processes, so Android keeps it running in the background.

See [Android](https://github.com/EdenEast/stenna/blob/main/docs/dev/development.md#android) in the developer guide to build it.

## First run

Stenna opens a short setup guide. It helps you choose a voice model and check your microphone. On a computer, you can also try dictation.

1. Choose **Download & open Stenna** at the end. On a computer you can also choose **Download now** while you try dictation. The default speech setup is about 850 MB.
2. Each file is checked against a pinned checksum. An interrupted download picks up where it stopped.
3. On a computer, choose the output to record in **Settings → Recording**.

You can also choose **Skip setup**, and download models later in **Settings → Models**. Stenna cannot record until they are downloaded. If the models are still missing the next time Stenna starts, it downloads the default speech model on its own.

Stenna downloads models, and checks for a new version of itself once a day. It downloads nothing else unless you ask.

On a computer, Stenna then lives in the system tray. Closing the window does not stop a recording. Click the tray icon to bring the window back, or choose **Quit** from the tray menu to exit. To use less memory while Stenna sits in the tray, turn on **Release window memory when closed** in **Settings → Performance**.

## Updates

Stenna can update itself if you installed it with the Windows installer, or run it as a Linux AppImage. A copy you built and run with `just run`, and any copy on a Mac, cannot. Build it again instead.

Once a day, Stenna checks GitHub for a new version. When there is one, a bar at the top of the window says so:

1. Choose **Update** to download it. Or choose **Later** to hide the bar until a newer version comes out.
2. Stenna checks that the download really comes from Stenna's releases.
3. When the download is done, choose **Restart now**. Stenna installs the new version and restarts.

Stenna never restarts on its own. **Restart now** works only when Stenna is not recording, dictating, or working on a meeting. While Stenna installs, it does not start a recording or a dictation.

In **Settings → Updates** you can:

- see which version you have,
- check for a new version now,
- turn the daily check off.

If an update fails, the bar says why. **Try again** downloads it again, and **Download page** opens the releases page. Download the new version there. This can happen with an AppImage in a folder you cannot write to, or one run through NixOS's `appimage-run`.

## Uninstall

On Windows, uninstall Stenna from Windows Settings.

Your meetings, recordings, models and settings stay in your data folder. Delete it yourself if you no longer want them. See [Your data](privacy-and-data.md#where-your-data-lives).
