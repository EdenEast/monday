import { defineConfig } from "vite";

export default defineConfig({
  server: {
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    // The main window, and the dictation overlay's own window.
    rollupOptions: { input: { main: "index.html", overlay: "overlay.html" } },
  },
});
