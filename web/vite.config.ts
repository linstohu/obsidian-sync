import { fileURLToPath } from "node:url";
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// The admin plane to proxy to during `pnpm dev`.
const admin = process.env.OBSYNC_ADMIN_URL ?? "http://127.0.0.1:8081";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) },
  },
  build: {
    // Embedded into the obsync binary; keep file names hashed and stable.
    assetsDir: "assets",
    sourcemap: false,
  },
  server: {
    proxy: {
      "/api": {
        target: admin,
        changeOrigin: true,
        // The admin plane only accepts writes whose Origin matches it.
        headers: { origin: admin },
      },
    },
  },
  test: {
    environment: "jsdom",
    include: ["src/**/*.test.{ts,tsx}"],
  },
});
