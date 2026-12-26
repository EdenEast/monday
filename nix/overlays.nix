# Adds `stenna` to another flake's nixpkgs. It is built with this flake's
# pinned nixpkgs, as `nix build` builds it. `stenna-cli` is a developer tool,
# so it is left out: `nix build .#stenna-cli` still builds it.
{withSystem, ...}: {
  # The names are fixed and the values lazy: nixpkgs needs an overlay's
  # names before `final` can be used.
  flake.overlays.default = final: _prev: let
    packages = withSystem final.stdenv.hostPlatform.system ({config, ...}: config.packages);
  in {
    inherit (packages) stenna;
  };
}
