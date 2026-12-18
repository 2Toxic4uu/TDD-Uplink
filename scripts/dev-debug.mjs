// `pnpm dev:debug`: `tauri dev` with the WebView2 DevTools port open, so playwright-cli can
// attach (`playwright-cli attach --cdp=http://127.0.0.1:<cdp port>`). Takes the first free
// Vite port from 1420 and DevTools port from 9222, so worktrees can run their app checks
// side by side. Dev only: the installed app never opens the port. Linux's WebKitGTK ignores it.
import { spawnSync } from "node:child_process";
import { connect } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";

const inUse = (port) =>
  new Promise((resolve) => {
    const s = connect(port, "127.0.0.1");
    s.once("connect", () => (s.destroy(), resolve(true)));
    s.once("error", () => resolve(false));
  });
const freePort = async (from) => {
  for (let port = from; port < from + 20; port++) if (!(await inUse(port))) return port;
  throw new Error(`no free port in ${from}-${from + 19}`);
};

const vite = await freePort(1420);
const cdp = await freePort(9222);
console.log(`dev:debug: Vite on ${vite}, DevTools on http://127.0.0.1:${cdp}`);

const result = spawnSync("pnpm", ["tauri", "dev", ...process.argv.slice(2)], {
  stdio: "inherit",
  shell: true,
  env: {
    ...process.env,
    DEV_PORT: String(vite), // read by vite.config.js
    TAURI_CONFIG: JSON.stringify({ build: { devUrl: `http://localhost:${vite}` } }),
    WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${cdp}`,
    // WebView2 refuses a profile already open with another DevTools port, so a second app
    // gets its own; the first keeps the normal one.
    ...(cdp !== 9222 && { WEBVIEW2_USER_DATA_FOLDER: join(tmpdir(), `tdd-uplink-webview-${cdp}`) }),
  },
});
process.exit(result.status ?? 1);
