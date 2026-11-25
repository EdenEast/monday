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
          # Loaded with dlopen at run time, so they must be on the library path.
          runtimeLibs = with pkgs; [
            wayland
            libxkbcommon
            vulkan-loader
            # Tauri's tray icon.
            libayatana-appindicator
            # The Tauri CLI that npm installs links to liblzma.
            xz
          ];
        in {
          default = pkgs.mkShell {
            packages = with pkgs; [
              # The toolchain itself comes from rust-toolchain.toml.
              rustup
              pkg-config
              # libopus is built from source by the opus crate.
              cmake
            ];

            buildInputs = with pkgs; [
              # Audio: cpal's PipeWire and ALSA hosts.
              pipewire
              alsa-lib
              # ort's build script downloads ONNX Runtime over native TLS.
              openssl
              # GPUI on Wayland.
              fontconfig
              freetype
              # Tauri's window, dialogs and tray.
              webkitgtk_4_1
              gtk3
              libsoup_3
            ] ++ runtimeLibs;

            # Sets LIBCLANG_PATH and the include paths bindgen needs for
            # PipeWire's bindings.
            nativeBuildInputs = [ pkgs.rustPlatform.bindgenHook ];

            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath runtimeLibs;

            # GTK's file picker aborts when it cannot find its settings schema.
            shellHook = ''
              export XDG_DATA_DIRS="$GSETTINGS_SCHEMAS_PATH:$XDG_DATA_DIRS"
            '';
          };
        });
    };
}
