import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri drives this config: fixed port, no obscuring of Rust errors, and a
// build target matching the WebKit that ships with macOS.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    fs: { allow: [".", "./core/tests/fixtures"] },
  },
  envPrefix: ["VITE_", "TAURI_"],
  build: {
    target: "safari15",
    minify: "esbuild",
    sourcemap: false,
    chunkSizeWarningLimit: 900,
  },
});
