import react from "@astrojs/react";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "astro/config";
import bigfaceLight from "./src/shiki/bigface-light.json" with { type: "json" };

export default defineConfig({
  site: "https://oir.qqntt.com",
  trailingSlash: "always",
  build: { format: "directory" },
  integrations: [react()],
  markdown: { shikiConfig: { theme: bigfaceLight } },
  vite: {
    plugins: [tailwindcss()],
  },
});
