# `nix develop` (or direnv) for working on Monday, `nix develop .#android`
# for the Android app, and `nix develop .#macos` to check the macOS code. The
# justfile's Android recipes and `just macos-check` enter theirs themselves.
{inputs, ...}: {
  perSystem = {
    lib,
    pkgs,
    self',
    rustToolchain,
    deps,
    ...
  }: let
    # Loaded with dlopen at run time, so they must be on the library path.
    runtimeLibs = with pkgs; [
      # Tauri's tray icon.
      libayatana-appindicator
      # The Tauri CLI that npm installs links to liblzma.
      xz
    ];
  in {
    devShells = {
      # The libraries and tools the packages build with, not their packaging
      # hooks. The Tauri CLI comes from `npm install`, as the justfile runs it.
      default = pkgs.mkShell {
        packages =
          [rustToolchain pkgs.nodejs pkgs.just pkgs.kdotool]
          ++ deps.tools;
        buildInputs = deps.core ++ deps.app ++ runtimeLibs;

        LD_LIBRARY_PATH = lib.makeLibraryPath runtimeLibs;
        inherit (deps.env) MONDAY_KDOTOOL CMAKE_GENERATOR;

        # GTK's file picker aborts when it cannot find its settings schema.
        shellHook = ''
          export XDG_DATA_DIRS="$GSETTINGS_SCHEMAS_PATH:$XDG_DATA_DIRS"
        '';
      };

      # The desktop shell plus Rust for Apple silicon and a C compiler for
      # macOS, to check the macOS code without a Mac: `just macos-check`.
      macos = let
        inherit (self'.devShells) default;
      in
        pkgs.mkShell {
          inputsFrom = [default];
          # Listed before the desktop shell's toolchain, so it comes first.
          packages = [
            (rustToolchain.override {targets = ["aarch64-apple-darwin"];})
            pkgs.cargo-zigbuild
            pkgs.zig
          ];
          inherit (default) LD_LIBRARY_PATH MONDAY_KDOTOOL;
        };

      # The desktop shell plus the Android SDK, NDK and emulator. Build
      # scripts such as libopus's and transcribe.cpp's still run on the host,
      # so they keep the desktop shell's tools.
      android = let
        # The Android SDK is unfree and needs its licence accepted.
        pkgsAndroid = import inputs.nixpkgs {
          inherit (pkgs.stdenv.hostPlatform) system;
          config = {
            allowUnfree = true;
            android_sdk.accept_license = true;
          };
        };
        androidSdk = pkgsAndroid.androidenv.composeAndroidPackages {
          platformVersions = ["36"];
          buildToolsVersions = ["36.0.0"];
          includeNDK = true;
          ndkVersion = "29.0.14206865";
          # An x86_64 image so the emulator runs under KVM.
          includeEmulator = true;
          includeSystemImages = true;
          systemImageTypes = ["default"];
          abiVersions = ["x86_64"];
        };
        sdk = "${androidSdk.androidsdk}/libexec/android-sdk";
        inherit (self'.devShells) default;
      in
        pkgs.mkShell {
          # Brings the desktop shell's packages and its `shellHook`.
          inputsFrom = [default];
          packages = [
            androidSdk.androidsdk
            pkgs.cargo-ndk
            pkgs.unzip
            pkgs.jdk17
          ];

          ANDROID_HOME = sdk;
          ANDROID_SDK_ROOT = sdk;
          ANDROID_NDK = "${sdk}/ndk/29.0.14206865";
          ANDROID_NDK_HOME = "${sdk}/ndk/29.0.14206865";
          ANDROID_NDK_ROOT = "${sdk}/ndk/29.0.14206865";
          # Tauri's name for the NDK.
          NDK_HOME = "${sdk}/ndk/29.0.14206865";
          JAVA_HOME = pkgs.jdk17.home;
          # `inputsFrom` passes packages on, not variables: the Tauri CLI
          # still needs liblzma.
          inherit (default) LD_LIBRARY_PATH MONDAY_KDOTOOL CMAKE_GENERATOR;
        };
    };
  };
}
