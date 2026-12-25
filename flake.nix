{
  description = "Stenna: a local-first meeting recorder and dictation app";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    flake-parts = {
      type = "github";
      owner = "hercules-ci";
      repo = "flake-parts";
      inputs.nixpkgs-lib.follows = "nixpkgs";
    };
    import-tree = {
      type = "github";
      owner = "vic";
      repo = "import-tree";
    };
    # The toolchain `rust-toolchain.toml` pins, which nixpkgs may not have yet.
    rust-overlay = {
      type = "github";
      owner = "oxalica";
      repo = "rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    treefmt-nix = {
      type = "github";
      owner = "numtide";
      repo = "treefmt-nix";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  # Every file under `nix/` is a flake-parts module. Files and folders whose
  # names start with `_` are left out, for plain Nix files they import.
  outputs = inputs:
    inputs.flake-parts.lib.mkFlake {inherit inputs;} {
      imports = [(inputs.import-tree ./nix)];
      # Stenna supports Linux and Windows; Nix builds the Linux app.
      systems = ["x86_64-linux" "aarch64-linux"];
    };
}
