# The arguments every `perSystem` module gets beyond flake-parts' own:
#   - `pkgs`, with rust-overlay.
#   - `rustToolchain`: the toolchain `rust-toolchain.toml` pins. The shells
#     and the packages build with this one, so they agree.
#   - `rustPlatform`: nixpkgs' Rust builders, on that toolchain.
#   - `deps`: what both the packages and the dev shell build Stenna with,
#     listed once so they cannot drift apart.
#
# See https://flake.parts/module-arguments#pkgs on replacing `pkgs`.
{inputs, ...}: {
  perSystem = {
    lib,
    pkgs,
    system,
    ...
  }: let
    rustToolchain = pkgs.rust-bin.fromRustupToolchainFile ../rust-toolchain.toml;
  in {
    _module.args = {
      pkgs = import inputs.nixpkgs {
        inherit system;
        overlays = [inputs.rust-overlay.overlays.default];
      };
      inherit rustToolchain;
      rustPlatform = pkgs.makeRustPlatform {
        cargo = rustToolchain;
        rustc = rustToolchain;
      };

      deps = with pkgs; {
        tools = [
          pkg-config
          # libopus, llama.cpp and transcribe.cpp build with CMake + Ninja.
          cmake
          ninja
          # PipeWire's bindings.
          rustPlatform.bindgenHook
        ];
        # What `stenna-core`, and so the CLI, links: cpal's PipeWire and ALSA
        # hosts, and OpenSSL for TLS.
        core = [pipewire alsa-lib openssl];
        # Tauri's window, dialogs, tray and Wayland overlay.
        app = [webkitgtk_4_1 gtk3 gtk-layer-shell libsoup_3 libayatana-appindicator];
        env = {
          # Read at compile time by `paste.rs`, so KDE app detection works
          # wherever the program is started from.
          STENNA_KDOTOOL = lib.getExe kdotool;
          # Faster parallel C/C++ builds than Makefiles for libopus,
          # transcribe.cpp and llama.cpp.
          CMAKE_GENERATOR = "Ninja";
        };
      };
    };
  };
}
