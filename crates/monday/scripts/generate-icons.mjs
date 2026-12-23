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
  await generateMac();
  // Android's debug resources replace the release ones of the same name.
  await generate("icon-debug", join(android, "debug/res"));
} finally {
  await rm(temporary, { recursive: true, force: true });
}

/** Writes `icon.icns`. A Mac's own icons leave a margin around the tile, so without one Monday's looks too big in the Dock. */
async function generateMac() {
  const svg = await readFile(join(icons, "icon.svg"), "utf8");
  const source = join(temporary, "icon-mac.svg");
  // Apple's grid: an 824 px tile in a 1024 px icon.
  await writeFile(source, svg.replace(/viewBox="[^"]+"/, 'viewBox="-7.77 -7.77 79.54 79.54"'));
  const generated = join(temporary, "icon-mac");
  await run(["icon", source, "--output", generated]);
  await copyFile(join(generated, "icon.icns"), join(icons, "icon.icns"));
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

  // Android (minSdk 26) uses adaptive vector drawables in mipmap-anydpi-v26,
  // so no per-density PNG mipmaps are needed.
  const viewBox = svg.match(/viewBox="([^"]+)"/)[1].split(/\s+/);
  const gradientColor = new Map(
    [...svg.matchAll(/<linearGradient\b[^>]*\bid="([^"]+)"[^>]*>[\s\S]*?stop-color="([^"]+)"/g)]
      .map(([, id, color]) => [id, color]),
  );
  const markPaths = [...svg.matchAll(/<path\b([^>]*)>/g)].map(([, attrs]) => {
    const d = attrs.match(/\bd="([^"]+)"/)[1];
    const fill = attrs.match(/\bfill="([^"]+)"/)?.[1] ?? "#FFFFFF";
    const urlId = fill.match(/^url\(#([^)]+)\)$/)?.[1];
    const color = urlId ? (gradientColor.get(urlId) ?? "#FFFFFF") : fill;
    const fillType = attrs.includes('fill-rule="evenodd"') ? ' android:fillType="evenOdd"' : "";
    return { d, color, fillType };
  });
  if (!markPaths.length) throw new Error(`${name}.svg has no mark paths`);

  const drawable = join(resources, "drawable");
  await mkdir(drawable, { recursive: true });

  // Adaptive icon foreground: the coloured mark, inset by mipmap-anydpi-v26.
  const foregroundPaths = markPaths.map(
    ({ d, color, fillType }) => `    <path android:fillColor="${color}"${fillType} android:pathData="${d}" />`,
  );
  await writeFile(join(drawable, "ic_launcher_foreground.xml"), `${header}
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="108dp" android:height="108dp"
    android:viewportWidth="${viewBox[2]}" android:viewportHeight="${viewBox[3]}">
${foregroundPaths.join("\n")}
</vector>
`);

  // Android status and themed icons use only the mark's silhouette, without its tile.
  const monoPaths = markPaths.map(
    ({ d, fillType }) => `    <path android:fillColor="#FFFFFFFF"${fillType} android:pathData="${d}" />`,
  );
  await writeFile(join(drawable, "ic_stat_monday.xml"), `${header}
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="24dp" android:height="24dp"
    android:viewportWidth="${viewBox[2]}" android:viewportHeight="${viewBox[3]}">
${monoPaths.join("\n")}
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
