import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import process from "node:process";
import { defineConfig } from "vite";

const host = process.env.TAURI_DEV_HOST;
const pkg = JSON.parse(
  readFileSync(resolve(import.meta.dirname, "package.json"), "utf8"),
) as { version: string };
const appVersion = process.env.TELPORA_BUILD_VERSION?.trim() || pkg.version;

export default defineConfig(() => ({
  plugins: [react(), tailwindcss()],
  define: {
    __TELPORA_VERSION__: JSON.stringify(appVersion),
  },
  resolve: {
    dedupe: ["react", "react-dom"],
  },
  build: {
    sourcemap: "hidden",
    rollupOptions: {
      input: {
        main: resolve(import.meta.dirname, "index.html"),
        tray: resolve(import.meta.dirname, "tray.html"),
      },
    },
  },
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
}));
