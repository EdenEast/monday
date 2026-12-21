# `nix develop` (or direnv) for working on Monday, and `nix develop .#android`
# for the Android app, which the justfile's Android recipes enter themselves.
{inputs, ...}: {
  perSystem = {
    lib,
    pkgs,
    self',
    rustToolchain,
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
      default = pkgs.mkShell {
        # Every tool and library the app's package builds with, Node.js and
        # the pinned Rust toolchain among them.
        inputsFrom = [self'.packages.monday];

        packages = [
          rustToolchain
          pkgs.just
          # KDE app detection for per-application dictation paste keys.
          pkgs.kdotool
        ];

        LD_LIBRARY_PATH = lib.makeLibraryPath runtimeLibs;
        # Read at compile time. Keeps KDE detection available when the binary
        # is launched outside this shell, including from the desktop menu.
        MONDAY_KDOTOOL = lib.getExe pkgs.kdotool;
        # The ONNX Runtime the package links, instead of a download from
        # `cdn.pyke.io` on the first build.
        ORT_LIB_PATH = "${pkgs.callPackage ./packages/_onnxruntime.nix {}}/lib";

        # GTK's file picker aborts when it cannot find its settings schema.
        shellHook = ''
          export XDG_DATA_DIRS="$GSETTINGS_SCHEMAS_PATH:$XDG_DATA_DIRS"
        '';
      };

      # The desktop shell plus the Android SDK, NDK and emulator. Build
      # scripts such as ort's and libopus's still run on the host, so they
      # keep the desktop shell's tools.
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
          inputsFrom = [default];
          packages = [
            androidSdk.androidsdk
            pkgs.cargo-ndk
            pkgs.unzip
            pkgs.jdk17
          ];

          ANDROID_HOME = sdk;
          ANDROID_SDK_ROOT = sdk;
          ANDROID_NDK_HOME = "${sdk}/ndk/29.0.14206865";
          # Tauri's name for the NDK.
          NDK_HOME = "${sdk}/ndk/29.0.14206865";
          JAVA_HOME = pkgs.jdk17.home;
          # `inputsFrom` passes packages on, not variables: the Tauri CLI
          # still needs liblzma. `ORT_LIB_PATH` is left out: the Android
          # recipes set their own.
          inherit (default) LD_LIBRARY_PATH MONDAY_KDOTOOL shellHook;
        };
    };
  };
}
