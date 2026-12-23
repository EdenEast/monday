# The headless tool, with every speech model and dictation cleanup:
# `nix run .#monday-cli -- --help`.
{
  perSystem = {
    lib,
    pkgs,
    rustPlatform,
    deps,
    ...
  }: let
    root = ../..;
  in {
    packages.monday-cli = rustPlatform.buildRustPackage {
      pname = "monday-cli";
      inherit ((lib.importTOML (root + "/Cargo.toml")).workspace.package) version;

      src = lib.fileset.toSource {
        inherit root;
        fileset = lib.fileset.unions [
          (root + "/Cargo.toml")
          (root + "/Cargo.lock")
          (root + "/.cargo")
          (root + "/crates/core")
          (root + "/crates/cli")
        ];
      };

      cargoLock.lockFile = root + "/Cargo.lock";
      cargoBuildFlags = ["--package" "monday-cli"];
      buildFeatures = ["cleanup"];

      nativeBuildInputs = deps.tools;
      # Nixpkgs builds libsqlite3-sys against the system library.
      buildInputs = deps.core ++ [pkgs.sqlite];

      env.CMAKE_GENERATOR = deps.env.CMAKE_GENERATOR;

      # `pkgs.ninja` is in `deps.tools` for CMake sub-builds, not as the
      # top-level builder; disable its Nixpkgs setup hook so cargo runs.
      dontUseNinjaBuild = true;
      dontUseNinjaCheck = true;
      dontUseNinjaInstall = true;

      # CI runs the tests.
      doCheck = false;

      # transcribe.cpp's libraries, on the program's `$ORIGIN/../lib`
      # search path (ARCHITECTURE Deployment (Linux)). The install hook
      # copies every name of each library; this keeps one, as the app does.
      postInstall = ''
        rm -rf $out/lib
        mkdir -p $out/lib
        cp -a target/${pkgs.stdenv.hostPlatform.rust.cargoShortTarget}/$cargoBuildType/transcribe-libs/. $out/lib/
      '';

      meta = {
        description = "Monday's headless tool: record, transcribe and manage models from a terminal";
        homepage = "https://github.com/EdenEast/monday";
        license = lib.licenses.mit;
        mainProgram = "monday-cli";
        platforms = ["x86_64-linux" "aarch64-linux"];
        sourceProvenance = [lib.sourceTypes.fromSource];
      };
    };
  };
}
