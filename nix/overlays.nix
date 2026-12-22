# Adds `monday` and `monday-cli` to another flake's nixpkgs. They are built
# with this flake's pinned nixpkgs, as `nix build` builds them.
{withSystem, ...}: {
  # The names are fixed and the values lazy: nixpkgs needs an overlay's
  # names before `final` can be used.
  flake.overlays.default = final: _prev: let
    packages = withSystem final.stdenv.hostPlatform.system ({config, ...}: config.packages);
  in {
    inherit (packages) monday monday-cli;
  };
}
