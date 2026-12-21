{
  description = "Monday development environment";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      systems = [ "x86_64-linux" "aarch64-linux" ];
      forEachSystem = nixpkgs.lib.genAttrs systems;
    in {
      devShells = forEachSystem (system:
        let
          pkgs = import nixpkgs { inherit system; };
          # The Android SDK is unfree and needs its licence accepted.
          pkgsAndroid = import nixpkgs {
            inherit system;
            config = {
              allowUnfree = true;
              android_sdk.accept_license = true;
            };
          };
          androidSdk = pkgsAndroid.androidenv.composeAndroidPackages {
            platformVersions = [ "36" ];
            buildToolsVersions = [ "36.0.0" ];
            includeNDK = true;
            ndkVersion = "29.0.14206865";
            # An x86_64 image so the emulator runs under KVM.
            includeEmulator = true;
            includeSystemImages = true;
            systemImageTypes = [ "default" ];
            abiVersions = [ "x86_64" ];
          };
          sdk = "${androidSdk.androidsdk}/libexec/android-sdk";
          # Loaded with dlopen at run time, so they must be on the library path.
          runtimeLibs = with pkgs; [
            # Tauri's tray icon.
            libayatana-appindicator
            # The Tauri CLI that npm installs links to liblzma.
            xz
          ];
        in rec {
          default = pkgs.mkShell {
            packages = with pkgs; [
              # The toolchain itself comes from rust-toolchain.toml.
              rustup
              pkg-config
              # libopus is built from source by the opus crate.
              cmake
              # KDE app detection for per-application dictation paste keys.
              kdotool
              # Builds the user guide website (`just docs`).
              mdbook
            ];

            buildInputs = with pkgs; [
              # Audio: cpal's PipeWire and ALSA hosts.
              pipewire
              alsa-lib
              # ort's build script downloads ONNX Runtime over native TLS.
              openssl
              # Tauri's window, dialogs, tray and Wayland overlay.
              webkitgtk_4_1
              gtk3
              gtk-layer-shell
              libsoup_3
            ] ++ runtimeLibs;

            # Sets LIBCLANG_PATH and the include paths bindgen needs for
            # PipeWire's bindings.
            nativeBuildInputs = [ pkgs.rustPlatform.bindgenHook ];

            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath runtimeLibs;
            # Keep KDE detection available when the binary is launched
            # outside this shell, including from the desktop menu.
            MONDAY_KDOTOOL = "${pkgs.kdotool}/bin/kdotool";

            # GTK's file picker aborts when it cannot find its settings schema.
            shellHook = ''
              export XDG_DATA_DIRS="$GSETTINGS_SCHEMAS_PATH:$XDG_DATA_DIRS"
            '';
          };

          # The desktop shell plus the Android SDK, NDK and emulator:
          # `nix develop .#android`. Build scripts such as ort's and libopus's
          # still run on the host, so they keep the desktop shell's tools.
          android = pkgs.mkShell {
            inputsFrom = [ default ];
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
            # still needs liblzma.
            LD_LIBRARY_PATH = default.LD_LIBRARY_PATH;
            MONDAY_KDOTOOL = default.MONDAY_KDOTOOL;

            shellHook = default.shellHook;
          };
        });
    };
}
