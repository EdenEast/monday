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
    deps,
    ...
  }: let
    root = ../..;
    app = root + "/crates/monday";
    tauri = app + "/src-tauri";
  in {
    packages.default = self'.packages.monday;
    packages.monday = rustPlatform.buildRustPackage {
      pname = "monday";
      inherit ((lib.importTOML (tauri + "/Cargo.toml")).package) version;

      # Only what the desktop build reads, so an edit to the tests or the
      # Android app does not rebuild it. The app's own workspace builds
      # `crates/core` by path, which takes its edition and lints from the
      # root workspace (which needs its other member, `crates/cli`, to load).
      # The root `.cargo/config.toml` sets the linker flags that keep
      # llama.cpp's and transcribe.cpp's ggml apart (ARCHITECTURE D8).
      src = lib.fileset.toSource {
        inherit root;
        fileset = lib.fileset.unions (
          map (path: root + path) [
            "/Cargo.toml"
            "/.cargo"
            "/crates/cli"
            "/crates/core"
          ]
          ++ map (path: app + path) [
            "/index.html"
            "/overlay.html"
            "/package.json"
            "/package-lock.json"
            "/tsconfig.json"
            "/vite.config.ts"
            "/src"
          ]
          ++ map (path: tauri + path) [
            "/.cargo"
            "/Cargo.toml"
            "/Cargo.lock"
            "/build.rs"
            "/tauri.conf.json"
            "/capabilities"
            "/icons"
            "/src"
          ]
        );
      };

      cargoRoot = "crates/monday/src-tauri";
      buildAndTestSubdir = "crates/monday/src-tauri";
      cargoDeps = rustPlatform.importCargoLock {lockFile = tauri + "/Cargo.lock";};

      npmRoot = "crates/monday";
      npmDeps = pkgs.importNpmLock {npmRoot = app;};

      nativeBuildInputs =
        deps.tools
        ++ [
          # Builds with the pinned toolchain's cargo, not nixpkgs'. The Tauri
          # CLI is nixpkgs', not the one `package-lock.json` pins.
          (pkgs.cargo-tauri.hook.override {cargo = rustToolchain;})
          pkgs.nodejs
          pkgs.importNpmLock.npmConfigHook
          # GTK's file picker aborts without its settings schema.
          pkgs.wrapGAppsHook3
        ];

      # Nixpkgs builds libsqlite3-sys against the system library.
      buildInputs = deps.core ++ deps.app ++ [pkgs.sqlite];

      inherit (deps) env;

      # `tauri.conf.json` turns bundling off for `just build`. The hook
      # installs from the .deb layout: the program, launcher and icons.
      # The launcher's category and comment come from here. A file, since
      # the hook splits these flags on spaces.
      tauriBuildFlags = [
        "--config"
        (pkgs.writeText "tauri.nix.conf.json" (builtins.toJSON {
          bundle = {
            active = true;
            category = "Productivity";
            shortDescription = "Local meeting recorder and dictation";
          };
        }))
      ];

      # `pkgs.ninja` is in `deps.tools` for CMake sub-builds, not as the
      # top-level builder; disable its Nixpkgs setup hook so cargo-tauri runs.
      dontUseNinjaBuild = true;
      dontUseNinjaCheck = true;
      dontUseNinjaInstall = true;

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
          --prefix LD_LIBRARY_PATH : ${lib.makeLibraryPath [pkgs.libayatana-appindicator]}
          # Pasting dictation. Tools already on the PATH come first.
          --suffix PATH : ${lib.makeBinPath [pkgs.wl-clipboard pkgs.wtype]}
        )
      '';

      meta = {
        description = "Local-first meeting recorder and dictation app";
        homepage = "https://github.com/EdenEast/monday";
        license = lib.licenses.mit;
        mainProgram = "monday";
        platforms = ["x86_64-linux" "aarch64-linux"];
        sourceProvenance = [lib.sourceTypes.fromSource];
      };
    };
  };
}
