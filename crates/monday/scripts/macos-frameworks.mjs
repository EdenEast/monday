// Gathers transcribe.cpp's libraries for Monday.app's Frameworks folder, where
// the program looks for them (see `.cargo/config.toml`). Tauri runs this before
// it packs the app, and `tauri.macos.conf.json` names the folder.
//
// `crates/core/build.rs` already picked each library once, under the name the
// loader asks for, in `<profile>/transcribe-libs` (ARCHITECTURE D29).
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, rmSync, statSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repoTarget = fileURLToPath(new URL("../../../target/", import.meta.url));
const target = process.env.CARGO_TARGET_DIR ? resolve(process.env.CARGO_TARGET_DIR) : repoTarget;
const profile = process.env.TAURI_ENV_DEBUG === "true" ? "debug" : "release";
// Cargo puts a build for a named `--target` in its own folder. Of the two, the
// one built last is this build's.
const candidates = [join(target, process.env.TAURI_ENV_TARGET_TRIPLE ?? "", profile), join(target, profile)]
  .map((dir) => join(dir, "transcribe-libs"))
  .filter((dir) => existsSync(dir));
const built = candidates.sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];
if (!built) {
  throw new Error(`transcribe.cpp's libraries are not in ${join(target, profile, "transcribe-libs")}`);
}
const libraries = readdirSync(built);
if (!libraries.some((file) => file.startsWith("libtranscribe"))) {
  throw new Error(`transcribe.cpp's libraries are not in ${built}`);
}
// Always here, whatever CARGO_TARGET_DIR says: tauri.macos.conf.json names it.
const frameworks = join(repoTarget, "macos-frameworks");
rmSync(frameworks, { recursive: true, force: true });
mkdirSync(frameworks, { recursive: true });
for (const file of libraries) {
  const copy = join(frameworks, file);
  copyFileSync(join(built, file), copy);
  // The app's signature is only valid if everything in it is signed too.
  execFileSync("codesign", ["--force", "--sign", process.env.APPLE_SIGNING_IDENTITY || "-", copy]);
}
console.log(`Gathered ${libraries.length} libraries from ${built} in ${frameworks}`);
