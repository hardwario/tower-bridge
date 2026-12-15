import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [svelte()],
  base: "/d/",
  build: {
    target: "es2022",
    outDir: "crates/tower-bridge-core/dashboard",
    emptyOutDir: true,
    assetsInlineLimit: () => true,
    rolldownOptions: {
      input: "dashboard.html",
      output: { entryFileNames: "[name].js", assetFileNames: "[name][extname]", codeSplitting: false },
    },
  },
});
