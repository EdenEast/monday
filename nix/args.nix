# The arguments every `perSystem` module gets beyond flake-parts' own:
#   - `pkgs`, with rust-overlay.
#   - `rustToolchain`: the toolchain `rust-toolchain.toml` pins. The shells
#     and the packages build with this one, so they agree.
#   - `rustPlatform`: nixpkgs' Rust builders, on that toolchain.
#
# See https://flake.parts/module-arguments#pkgs on replacing `pkgs`.
{inputs, ...}: {
  perSystem = {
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
    };
  };
}
