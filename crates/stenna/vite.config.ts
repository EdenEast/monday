import { defineConfig } from "vite";

// Every Tauri WebView target supports WOFF2; drop legacy `.woff` fallbacks
// from @fontsource stylesheets so they are not copied into the bundle.
const stripLegacyWoff = {
  name: "strip-legacy-woff",
  enforce: "pre" as const,
  transform(code: string, id: string) {
    if (!id.includes("@fontsource") || !id.endsWith(".css")) return null;
    return code.replace(/,\s*url\([^)]+\.woff\)\s*format\(['"]woff['"]\)/g, "");
  },
};

export default defineConfig({
  plugins: [stripLegacyWoff],
  server: {
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    // The main window, and the dictation overlay's own window.
    rollupOptions: { input: { main: "index.html", overlay: "overlay.html" } },
  },
});
