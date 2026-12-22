# The prebuilt ONNX Runtime that `ort` downloads while it builds. The Nix
# sandbox has no network, so this fetches the same file ahead of time, and
# `ORT_LIB_PATH` points `ort` at it. Nixpkgs' own ONNX Runtime is too old for
# `ort` (ARCHITECTURE Deployment (Nix)).
#
# When `ort` is updated, take the version and hashes from the "none" lines of
# `build/download/dist.tsv` in the new `ort-sys` crate. Convert each hash with
# `nix hash convert --hash-algo sha256 <hex>`. Then set `ortSys` to the new
# crate's version. Until then, the flake refuses to evaluate: `ort` would
# link this runtime anyway, and fail only when it loads a model.
{
  lib,
  stdenv,
  stdenvNoCC,
  fetchurl,
  xz,
}: let
  ortSys = "2.0.0-rc.15";
  version = "1.31.0";
  hashes = {
    x86_64-unknown-linux-gnu = "sha256-AqrA07SScCYpIIiYbXo3fGV8iHYbHAaL4hemezVEdng=";
    aarch64-unknown-linux-gnu = "sha256-OAwbY+7fVnHns55KoPbDd+zDUcOnsBrnCKcH5z+1Rwk=";
  };
  target = stdenv.hostPlatform.rust.rustcTarget;

  lockedOrtSys = lock:
    map (crate: crate.version)
    (lib.filter (crate: crate.name == "ort-sys") (lib.importTOML lock).package);
  lockfiles = [../../Cargo.lock ../../crates/monday/src-tauri/Cargo.lock];
in
  assert lib.assertMsg (lib.all (lock: lockedOrtSys lock == [ortSys]) lockfiles)
  "ort-sys is no longer ${ortSys} in every Cargo.lock: update nix/packages/_onnxruntime.nix";
    stdenvNoCC.mkDerivation {
      pname = "onnxruntime-prebuilt";
      inherit version;

      src = fetchurl {
        url = "https://cdn.pyke.io/0/pyke:ort-rs/ms@${version}/${target}.tar.lzma2";
        hash = hashes.${target} or (throw "no prebuilt ONNX Runtime for ${target}");
      };

      nativeBuildInputs = [xz];
      dontUnpack = true;

      # A tar file in a raw LZMA2 stream, holding the one `libonnxruntime.a`.
      installPhase = ''
        runHook preInstall
        mkdir -p $out/lib
        xz --decompress --stdout --format=raw --lzma2=dict=256MiB $src | tar -x -C $out/lib
        runHook postInstall
      '';

      meta = {
        description = "Prebuilt static ONNX Runtime, as the ort crate downloads it";
        homepage = "https://ort.pyke.io";
        license = lib.licenses.mit;
        sourceProvenance = [lib.sourceTypes.binaryNativeCode];
        platforms = ["x86_64-linux" "aarch64-linux"];
      };
    }
