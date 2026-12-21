# The headless tool, with every speech model and dictation cleanup:
# `nix run .#monday-cli -- --help`.
{
  perSystem = {
    lib,
    pkgs,
    rustPlatform,
    ...
  }: let
    root = ../..;
  in {
    packages.monday-cli = pkgs.callPackage (
      {
        stdenv,
        pkg-config,
        cmake,
        pipewire,
        alsa-lib,
        openssl,
        oniguruma,
        sqlite,
      }:
        rustPlatform.buildRustPackage {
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
          buildFeatures = ["cleanup" "transcribe"];

          nativeBuildInputs = [pkg-config cmake rustPlatform.bindgenHook];
          # Nixpkgs builds openssl-sys, libsqlite3-sys and onig_sys (for the
          # tokenizers) against system libraries, not their bundled copies.
          buildInputs = [pipewire alsa-lib openssl sqlite oniguruma];

          env.ORT_LIB_PATH = "${pkgs.callPackage ./_onnxruntime.nix {}}/lib";

          # CI runs the tests.
          doCheck = false;

          # transcribe.cpp's libraries, on the program's `$ORIGIN/../lib`
          # search path (ARCHITECTURE Deployment (Linux)). The install hook
          # copies every name of each library; this keeps one, as the app does.
          postInstall = ''
            rm -rf $out/lib
            mkdir -p $out/lib
            cp -a target/${stdenv.hostPlatform.rust.cargoShortTarget}/$cargoBuildType/transcribe-libs/. $out/lib/
          '';

          meta = {
            description = "Monday's headless tool: record, transcribe and manage models from a terminal";
            homepage = "https://github.com/EdenEast/monday";
            license = lib.licenses.mit;
            mainProgram = "monday-cli";
            platforms = lib.platforms.linux;
            sourceProvenance = [lib.sourceTypes.fromSource lib.sourceTypes.binaryNativeCode];
          };
        }
    ) {};
  };
}
