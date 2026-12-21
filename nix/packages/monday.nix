# The desktop app: `nix build` or `nix run`. It builds the page with npm and
# the Rust side with `cargo tauri build`, from the lockfiles, without the
# network (ARCHITECTURE Deployment (Nix)).
{
  perSystem = {
    lib,
    pkgs,
    self',
    rustPlatform,
    rustToolchain,
    ...
  }: let
    root = ../..;
    app = root + "/crates/monday";
    tauri = app + "/src-tauri";
  in {
    packages.default = self'.packages.monday;
    packages.monday = pkgs.callPackage (
      {
        cargo-tauri,
        nodejs,
        importNpmLock,
        pkg-config,
        cmake,
        wrapGAppsHook3,
        pipewire,
        alsa-lib,
        openssl,
        webkitgtk_4_1,
        gtk3,
        gtk-layer-shell,
        libsoup_3,
        libayatana-appindicator,
        oniguruma,
        sqlite,
        kdotool,
        wl-clipboard,
        wtype,
        writeText,
      }:
        rustPlatform.buildRustPackage {
          pname = "monday";
          inherit ((lib.importTOML (tauri + "/Cargo.toml")).package) version;

          # The app's own workspace builds `crates/core` by path, which takes
          # its edition and lints from the root workspace (which needs its
          # other member, `crates/cli`, to load). The root
          # `.cargo/config.toml` sets the linker flags that keep llama.cpp's
          # and transcribe.cpp's ggml apart (ARCHITECTURE D8).
          src = lib.fileset.toSource {
            inherit root;
            fileset = lib.fileset.unions [
              (root + "/Cargo.toml")
              (root + "/.cargo")
              (root + "/crates/cli")
              (root + "/crates/core")
              (lib.fileset.difference app (lib.fileset.maybeMissing (app + "/node_modules")))
            ];
          };

          cargoRoot = "crates/monday/src-tauri";
          buildAndTestSubdir = "crates/monday/src-tauri";
          cargoDeps = rustPlatform.importCargoLock {lockFile = tauri + "/Cargo.lock";};

          npmRoot = "crates/monday";
          npmDeps = importNpmLock {npmRoot = app;};

          nativeBuildInputs = [
            # Builds with the pinned toolchain's cargo, not nixpkgs'.
            (cargo-tauri.hook.override {cargo = rustToolchain;})
            nodejs
            importNpmLock.npmConfigHook
            pkg-config
            # libopus, llama.cpp and transcribe.cpp build with CMake.
            cmake
            # PipeWire's bindings.
            rustPlatform.bindgenHook
            # GTK's file picker aborts without its settings schema.
            wrapGAppsHook3
          ];

          buildInputs = [
            pipewire
            alsa-lib
            # Nixpkgs builds these `-sys` crates against system libraries,
            # not their bundled copies: openssl-sys, libsqlite3-sys, and
            # onig_sys for the tokenizers.
            openssl
            sqlite
            oniguruma
            webkitgtk_4_1
            gtk3
            gtk-layer-shell
            libsoup_3
            libayatana-appindicator
          ];

          env = {
            ORT_LIB_PATH = "${pkgs.callPackage ./_onnxruntime.nix {}}/lib";
            # Read at compile time by `paste.rs`, for KDE app detection.
            MONDAY_KDOTOOL = lib.getExe kdotool;
          };

          # `tauri.conf.json` turns bundling off for `just build`. The hook
          # installs from the .deb layout: the program, launcher and icons.
          # The launcher's category and comment come from here. A file, since
          # the hook splits these flags on spaces.
          tauriBuildFlags = [
            "--config"
            (writeText "tauri.nix.conf.json" (builtins.toJSON {
              bundle = {
                active = true;
                category = "Productivity";
                shortDescription = "Local meeting recorder and dictation";
              };
            }))
          ];

          # CI runs the tests. Here they would build everything again in the
          # test profile.
          doCheck = false;

          # transcribe.cpp's libraries, where the program's `$ORIGIN/../lib`
          # search path finds them (ARCHITECTURE Deployment (Linux)).
          postInstall = ''
            mkdir -p $out/lib
            cp -a "$targetDir/transcribe-libs/." $out/lib/
          '';

          preFixup = ''
            gappsWrapperArgs+=(
              # The tray icon's library is loaded at run time.
              --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath [libayatana-appindicator]}
              # Pasting dictation. Tools already on the PATH come first.
              --suffix PATH : ${lib.makeBinPath [wl-clipboard wtype]}
            )
          '';

          meta = {
            description = "Local-first meeting recorder and dictation app";
            homepage = "https://github.com/EdenEast/monday";
            license = lib.licenses.mit;
            mainProgram = "monday";
            platforms = lib.platforms.linux;
            # Its prebuilt ONNX Runtime.
            sourceProvenance = [lib.sourceTypes.fromSource lib.sourceTypes.binaryNativeCode];
          };
        }
    ) {};
  };
}
