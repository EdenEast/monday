// Gathers transcribe.cpp's libraries for Monday.app's Frameworks folder, where
// the program looks for them (see `.cargo/config.toml`). Tauri runs this before
// it packs the app, and `tauri.macos.conf.json` names the folder.
import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync, readdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const target = fileURLToPath(new URL("../../../target/", import.meta.url));
const built = join(target, process.env.TAURI_ENV_DEBUG === "true" ? "debug" : "release");
const frameworks = join(target, "macos-frameworks");

// Monday's own library is for Android. On a Mac it is part of the program.
const libraries = readdirSync(built).filter((file) => /\.(dylib|so)$/.test(file) && file !== "libmonday_lib.dylib");
if (!libraries.some((file) => file.startsWith("libtranscribe"))) {
  throw new Error(`transcribe.cpp's libraries are not in ${built}`);
}
rmSync(frameworks, { recursive: true, force: true });
mkdirSync(frameworks, { recursive: true });
for (const file of libraries) {
  const copy = join(frameworks, file);
  copyFileSync(join(built, file), copy);
  // The app's signature is only valid if everything in it is signed too.
  execFileSync("codesign", ["--force", "--sign", process.env.APPLE_SIGNING_IDENTITY ?? "-", copy]);
}
console.log(`Gathered ${libraries.length} libraries in ${frameworks}`);
