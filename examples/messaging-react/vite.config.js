import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

const localPath = relative => fileURLToPath(new URL(relative, import.meta.url));

export default defineConfig({
  server: {
    host: "127.0.0.1",
    port: 5173,
    strictPort: true,
    // Both the example worker and the source-installed SDK live outside this app.
    fs: { allow: [localPath("./"), localPath("../messaging-js/"), localPath("../../packages/client/")] },
    proxy: {
      "/sleepapi": {
        target: process.env.SLEEPAPI_BASE_URL ?? "http://127.0.0.1:3000",
        changeOrigin: true,
        rewrite: path => path.replace(/^\/sleepapi/, ""),
      },
    },
  },
});
