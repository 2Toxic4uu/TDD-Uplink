import { defineConfig } from "vite";
import { sveltekit } from "@sveltejs/kit/vite";
import adapter from "@sveltejs/adapter-static";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";
import tailwindcss from "@tailwindcss/vite";
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(() => ({
  plugins: [
    tailwindcss(),
    // Tauri has no Node.js server, so the app is a static SPA with index.html as the fallback
    // (https://v2.tauri.app/start/frontend/sveltekit/)
    sveltekit({ preprocess: vitePreprocess(), adapter: adapter({ fallback: "index.html" }) }),
  ],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  // (`pnpm dev:debug` picks a free one and passes it in DEV_PORT)
  server: {
    port: Number(process.env.DEV_PORT) || 1420,
    strictPort: true,
    host: host || "127.0.0.1",
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    // Compile the UI while cargo builds the app, not only once the window asks for it.
    warmup: { clientFiles: ["./src/routes/**/*.svelte", "./src/lib/**/*.svelte", "./src/app.css"] },
    watch: {
      // 3. tell Vite to ignore the Rust side; the workspace `target` holds hundreds of
      // thousands of build files, and watching them stalled `pnpm dev` for about a minute.
      ignored: ["**/src-tauri/**", "**/crates/**", "**/target/**"],
    },
  },
}));
