# Adds `monday` and `monday-cli` to another flake's nixpkgs. They are built
# with this flake's pinned nixpkgs, as `nix build` builds them.
{withSystem, ...}: {
  flake.overlays.default = final: _prev:
    withSystem final.stdenv.hostPlatform.system ({config, ...}: {
      inherit (config.packages) monday monday-cli;
    });
}
