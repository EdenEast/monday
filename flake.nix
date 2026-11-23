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
          runtimeLibs = with pkgs; [ wayland libxkbcommon vulkan-loader ];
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
            ] ++ runtimeLibs;

            # Sets LIBCLANG_PATH and the include paths bindgen needs for
            # PipeWire's bindings.
            nativeBuildInputs = [ pkgs.rustPlatform.bindgenHook ];

            LD_LIBRARY_PATH = pkgs.lib.makeLibraryPath runtimeLibs;
          };
        });
    };
}
