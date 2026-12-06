import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

export default defineConfig({
  base: "/panel/",
  plugins: [react(), tailwindcss()],
  server: {
    proxy: {
      "/panel/api": "http://127.0.0.1:8080",
      "/api": "http://127.0.0.1:8080",
    },
  },
});
