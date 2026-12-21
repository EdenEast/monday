# The prebuilt ONNX Runtime that `ort` downloads while it builds. The Nix
# sandbox has no network, so this fetches the same file ahead of time, and
# `ORT_LIB_PATH` points `ort` at it. Nixpkgs' own ONNX Runtime is too old for
# `ort` (ARCHITECTURE Deployment (Nix)).
#
# When `ort` is updated, take the version and hashes from the "none" lines of
# `build/download/dist.tsv` in the new `ort-sys` crate. Convert each hash with
# `nix hash convert --hash-algo sha256 <hex>`.
{
  lib,
  stdenv,
  stdenvNoCC,
  fetchurl,
  xz,
}: let
  version = "1.31.0";
  hashes = {
    x86_64-unknown-linux-gnu = "sha256-AqrA07SScCYpIIiYbXo3fGV8iHYbHAaL4hemezVEdng=";
    aarch64-unknown-linux-gnu = "sha256-OAwbY+7fVnHns55KoPbDd+zDUcOnsBrnCKcH5z+1Rwk=";
  };
  target = stdenv.hostPlatform.rust.rustcTarget;
in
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
