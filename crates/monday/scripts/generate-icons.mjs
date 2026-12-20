import { copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { run } from "@tauri-apps/cli";

const app = fileURLToPath(new URL("../", import.meta.url));
const icons = join(app, "src-tauri/icons");
const android = join(app, "src-tauri/gen/android/app/src");
const temporary = await mkdtemp(join(tmpdir(), "monday-icons-"));

try {
  const release = await generate("icon", join(android, "main/res"));
  await copyFile(join(release, "icon.ico"), join(icons, "icon.ico"));
  // Android's debug resources replace the release ones of the same name.
  await generate("icon-debug", join(android, "debug/res"));
} finally {
  await rm(temporary, { recursive: true, force: true });
}

/** Writes `<name>.png` and the Android resources from `icons/<name>.svg`. Returns Tauri's output folder. */
async function generate(name, resources) {
  const source = join(icons, `${name}.svg`);
  const svg = await readFile(source, "utf8");
  const header = `<?xml version="1.0" encoding="utf-8"?>
<!-- Generated from icons/${name}.svg by npm run icons. -->`;

  const generated = join(temporary, name);
  await run(["icon", source, "--output", generated]);
  // The 256px PNG is for the tray, and release's is also for Linux hicolor.
  await copyFile(join(generated, "128x128@2x.png"), join(icons, `${name}.png`));

  // Android's adaptive icon draws its own tile shape, so its foreground is the
  // mark without the tile, padded to stay inside the launcher's safe zone.
  const foregroundSource = join(temporary, `${name}-foreground.svg`);
  const generatedForeground = join(temporary, `${name}-foreground`);
  await writeFile(foregroundSource, svg
    .replace(/^  <rect .*\r?\n/gm, "")
    .replace(/viewBox="[^"]+"/, 'viewBox="-19.43 -19.43 102.86 102.86"'));
  await run(["icon", foregroundSource, "--output", generatedForeground]);

  for (const density of ["mdpi", "hdpi", "xhdpi", "xxhdpi", "xxxhdpi"]) {
    const directory = `mipmap-${density}`;
    await mkdir(join(resources, directory), { recursive: true });
    for (const [from, file] of [
      [generated, "ic_launcher.png"],
      [generated, "ic_launcher_round.png"],
      [generatedForeground, "ic_launcher_foreground.png"],
    ]) {
      await copyFile(join(from, "android", directory, file), join(resources, directory, file));
    }
  }

  // Android status and themed icons use only the mark's silhouette, without its tile.
  const viewBox = svg.match(/viewBox="([^"]+)"/)[1].split(/\s+/);
  const paths = [...svg.matchAll(/<path\b[^>]*\bd="([^"]+)"/g)].map(([tag, path]) => {
    const fillType = tag.includes('fill-rule="evenodd"') ? ' android:fillType="evenOdd"' : "";
    return `    <path android:fillColor="#FFFFFFFF"${fillType} android:pathData="${path}" />`;
  });
  if (!paths.length) throw new Error(`${name}.svg has no mark paths`);
  const drawable = join(resources, "drawable");
  await mkdir(drawable, { recursive: true });
  await writeFile(join(drawable, "ic_stat_monday.xml"), `${header}
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="24dp" android:height="24dp"
    android:viewportWidth="${viewBox[2]}" android:viewportHeight="${viewBox[3]}">
${paths.join("\n")}
</vector>
`);

  // The adaptive icon's background is the tile's gradient, the first in the SVG.
  const [top, bottom] = [...svg.matchAll(/stop-color="([^"]+)"/g)].map(([, color]) => color);
  await writeFile(join(drawable, "ic_launcher_background.xml"), `${header}
<shape xmlns:android="http://schemas.android.com/apk/res/android">
    <gradient android:angle="270" android:startColor="${top}" android:endColor="${bottom}" />
</shape>
`);
  return generated;
}
