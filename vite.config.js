import { defineConfig } from "vite";
import { sveltekit } from "@sveltejs/kit/vite";

// @ts-expect-error node builtins have no type declarations under this SPA tsconfig
import { readFile } from "node:fs/promises";
// @ts-expect-error node builtins have no type declarations under this SPA tsconfig
import { resolve, normalize } from "node:path";
// @ts-expect-error node builtins have no type declarations under this SPA tsconfig
import { execSync } from "node:child_process";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

// SPIKE (2026-10-08): dev-only surface for the recovered Kyma design-pass
// (VTT). Files live under dev/vtt/ and are served at /dev-vtt/* by a dev
// middleware only (configureServer never runs during `vite build`), so they
// never enter the production build.
function vttDevSurface() {
  return {
    name: "vtt-dev-surface",
    /** @param {import("vite").ViteDevServer} server */
    configureServer(server) {
      const root = resolve(server.config.root, "dev/vtt");
      /** @type {Record<string, string>} */
      const mime = {
        ".html": "text/html",
        ".js": "text/javascript",
        ".css": "text/css",
        ".json": "application/json",
      };
      server.middlewares.use(
        "/dev-vtt",
        /**
         * @param {any} req
         * @param {any} res
         * @param {() => void} next
         */
        async (req, res, next) => {
          try {
            const rel = normalize(decodeURIComponent(req.url || "/")).replace(/^[./\\]+/, "");
            if (!rel) return next();
            const file = resolve(root, rel);
            if (!file.startsWith(root)) return next();
            const data = await readFile(file);
            const ext = "." + (rel.split(".").pop() || "").toLowerCase();
            res.setHeader("Content-Type", mime[ext] || "application/octet-stream");
            res.end(data);
          } catch {
            next();
          }
        }
      );
    },
  };
}

// kyma-version-stamp-v1: build identity (`<semver>+<short-sha>`) captured at
// config time for the TopBar chip. Any stamp failure degrades to
// `<semver>+unknown` with a warning - the build must never fail on stamping.
async function computeVersionStamp() {
  let pkgVersion = "0.0.0";
  try {
    const raw = await readFile("package.json", "utf-8");
    pkgVersion = JSON.parse(raw).version ?? pkgVersion;
  } catch (err) {
    console.warn(`[kyma-version-stamp] package.json version unavailable: ${err}`);
  }
  let gitSha = "unknown";
  try {
    gitSha = execSync("git rev-parse --short HEAD", { encoding: "utf-8" }).trim() || "unknown";
  } catch (err) {
    console.warn(`[kyma-version-stamp] git rev-parse failed, stamping as +unknown: ${err}`);
  }
  return `${pkgVersion}+${gitSha}`;
}

// https://vite.dev/config/
export default defineConfig(async () => {
  const stamp = await computeVersionStamp();
  return {
  plugins: [sveltekit(), vttDevSurface()],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || "127.0.0.1",
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    // The browser dev stand-in for the cast view reads the archetypes pack.
    fs: { allow: ["src-tauri/data/archetypes"] },
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
  define: {
    // kyma-version-stamp-v1: compile-time constant read by TopBar.svelte.
    __KYM_VERSION__: JSON.stringify(stamp),
  },
  };
});
