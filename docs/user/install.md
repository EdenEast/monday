# Install Monday

Monday runs on Windows and on Linux (Wayland). An Android app is in progress.

There are no downloadable releases yet. You build Monday from this repository.

## Windows

### What you need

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

The first build takes a while. It downloads ONNX Runtime and the installer tools.

The installer is written to `target/release/bundle/nsis/Monday_<version>_x64-setup.exe`. Run it to install Monday.

- It installs for your user only, in `%LOCALAPPDATA%\Programs\Monday`.
- It does not need administrator rights.
- It is not signed. Windows SmartScreen may warn you on another PC. Choose **More info**, then **Run anyway**.

### Or run it without installing

```sh
just run
```

This builds Monday and starts it straight away.

## Linux

Linux support needs Wayland and PipeWire. X11 is not supported. There are no Linux packages yet.

### What you need

- Rust, CMake and Node.js, as on Windows.
- PipeWire, ALSA, OpenSSL and clang.
- For the app window: WebKitGTK 4.1, GTK 3, libsoup 3 and libayatana-appindicator.

With Nix, the repository's flake provides all of these except Node.js. With [direnv](https://direnv.net), allow the folder once and the tools load whenever you enter it:

```sh
direnv allow        # or: nix develop
```

### Build and run

```sh
just run
```

### Things to know on Linux

- **Tray icon.** Your desktop needs a tray host. GNOME needs an AppIndicator extension. Without a tray, run `monday` again to open the window.
- **Shortcuts.** See [Shortcuts](shortcuts.md#linux) for how they work on each desktop.
- **Computer audio.** Monday records what plays on the chosen output through PipeWire. Under plain ALSA it can only record the microphone.

## Android

The Android app is in progress. It records the phone's microphone, for meetings in a room.

On first launch it asks for the microphone and notifications. A notification shows while it records or processes, so Android keeps it running in the background.

See [Android](https://github.com/EdenEast/monday/blob/main/docs/dev/development.md#android) in the developer guide to build it.

## First run

1. Monday opens a short setup guide.
2. It downloads the speech models, about 1.1 GB. This is the only thing it downloads unless you ask for more. Each file is checked against a pinned checksum. An interrupted download picks up where it stopped.
3. Choose your microphone and the output to record in **Settings → Recording**.

Monday then lives in the system tray. Closing the window does not stop a recording. Click the tray icon to bring the window back, or choose **Quit** from the tray menu to exit.

## Uninstall

On Windows, uninstall Monday from Windows Settings.

Your meetings, recordings, models and settings stay in your data folder. Delete it yourself if you no longer want them. See [Your data](privacy-and-data.md#where-your-data-lives).
