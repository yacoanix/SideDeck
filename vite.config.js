import { defineConfig, configDefaults } from "vitest/config";
import { sveltekit } from "@sveltejs/kit/vite";
import adapter from "@sveltejs/adapter-static";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({
  // Tauri has no Node.js server to do SSR, so the editor is a static SPA: adapter-static
  // with a fallback to index.html (`ssr = false` in src/routes/+layout.ts).
  // See: https://v2.tauri.app/start/frontend/sveltekit/
  plugins: [
    sveltekit({
      preprocess: vitePreprocess(),
      adapter: adapter({ fallback: "index.html" }),
      // The app is replaced by the updater, never redeployed under a running page.
      version: { pollInterval: 0 },
    }),
  ],

  test: { exclude: [...configDefaults.exclude] },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || "127.0.0.1",
    // The editor preview loads the tablet panel's own scripts and stylesheet.
    fs: { allow: ["panel"] },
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
