import { copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { run } from "@tauri-apps/cli";

const app = fileURLToPath(new URL("../", import.meta.url));
const icons = join(app, "src-tauri/icons");
const resources = join(app, "src-tauri/gen/android/app/src/main/res");
const source = join(icons, "icon.svg");
const debugSource = join(icons, "icon-debug.svg");
const generated = await mkdtemp(join(tmpdir(), "monday-icons-"));
const generatedDebug = await mkdtemp(join(tmpdir(), "monday-icons-debug-"));

try {
  await run(["icon", source, "--output", generated]);
  await copyFile(join(generated, "icon.ico"), join(icons, "icon.ico"));
  // Keep the 256px PNG used by the tray and Linux hicolor installation.
  await copyFile(join(generated, "128x128@2x.png"), join(icons, "icon.png"));

  // Generate the 256px debug tray PNG from icon-debug.svg.
  await run(["icon", debugSource, "--output", generatedDebug]);
  await copyFile(join(generatedDebug, "128x128@2x.png"), join(icons, "icon-debug.png"));
  for (const density of ["mdpi", "hdpi", "xhdpi", "xxhdpi", "xxxhdpi"]) {
    const directory = `mipmap-${density}`;
    for (const name of ["ic_launcher.png", "ic_launcher_round.png", "ic_launcher_foreground.png"]) {
      await copyFile(join(generated, "android", directory, name), join(resources, directory, name));
    }
  }

  // Android status icons use only the mark's white silhouette, without its tile.
  const svg = await readFile(source, "utf8");
  const viewBox = svg.match(/viewBox="([^"]+)"/)[1].split(/\s+/);
  const paths = [...svg.matchAll(/<path\b[^>]*\bd="([^"]+)"/g)];
  if (!paths.length) throw new Error("The source icon has no mark paths");
  const drawable = join(resources, "drawable");
  await mkdir(drawable, { recursive: true });
  await writeFile(join(drawable, "ic_stat_monday.xml"), `<?xml version="1.0" encoding="utf-8"?>
<!-- Generated from icons/icon.svg by npm run icons. -->
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="24dp" android:height="24dp"
    android:viewportWidth="${viewBox[2]}" android:viewportHeight="${viewBox[3]}">
${paths.map(([, path]) => `    <path android:fillColor="#FFFFFFFF" android:pathData="${path}" />`).join("\n")}
</vector>
`);
} finally {
  await rm(generated, { recursive: true, force: true });
  await rm(generatedDebug, { recursive: true, force: true });
}
