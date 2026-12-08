import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// MoonFros Player frontend. The Tauri shell loads this dev server over loopback.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: {
    host: "127.0.0.1",
    port: 5173,
    strictPort: true,
  },
  envPrefix: ["VITE_", "TAURI_"],
  build: {
    // WebView2 on Windows 10/11 is Chromium 105+.
    target: "chrome105",
    minify: false,
    sourcemap: false,
  },
});
