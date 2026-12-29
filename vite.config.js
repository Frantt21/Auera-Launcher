import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { fileURLToPath } from "node:url";

export default defineConfig({
  plugins: [svelte()],
  root: "ui",
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    target: "chrome105",
    // El CSS usa backdrop-filter con prefijo -webkit (WebKitGTK). Con Safari
    // como objetivo, Lightning CSS conserva y genera ambas variantes; sin él
    // colapsa el par y deja solo -webkit, que WebView2 (Windows) ignora.
    cssTarget: ["chrome105", "safari15"],
    outDir: "dist",
    emptyOutDir: true,
    rollupOptions: {
      input: {
        main: fileURLToPath(new URL("./ui/index.html", import.meta.url)),
        overlay: fileURLToPath(new URL("./ui/overlay.html", import.meta.url)),
        "overlay-menu": fileURLToPath(new URL("./ui/overlay-menu.html", import.meta.url)),
      },
    },
  },
});
