# `nix fmt` formats the Nix files; `nix flake check` checks them.
# Rust keeps `cargo fmt` (docs/dev/development.md#checks).
{inputs, ...}: {
  imports = [inputs.treefmt-nix.flakeModule];
  perSystem.treefmt.programs = {
    alejandra.enable = true;
    deadnix.enable = true;
    statix.enable = true;
  };
}
