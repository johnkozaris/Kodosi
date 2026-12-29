import { defineConfig } from "vite";

export default defineConfig({
  root: "kit",
  base: "./",
  resolve: { tsconfigPaths: true },
  build: {
    outDir: "../dist",
    emptyOutDir: true,
    target: "es2023",
  },
});
