import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import process from "node:process";
import { fileURLToPath, URL } from 'node:url'
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(({ mode }) => ({
  plugins: [vue(), mode === "mobile" && {
    name: "mobile-entry",
    transformIndexHtml: {
      order: "pre",
      handler: (html) => html
        .replace("/src/main.ts", "/src/mobile.ts")
        .replace("initial-scale=1.0", "initial-scale=1.0, viewport-fit=cover, interactive-widget=resizes-content")
        .replace('lang="en"', 'lang="zh-CN"'),
    },
  }],
  build: mode === "mobile" ? { outDir: "dist-mobile", target: "chrome105" } : {},
   resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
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
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
