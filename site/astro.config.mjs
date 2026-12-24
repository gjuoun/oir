import { satteri } from "@astrojs/markdown-satteri";
import react from "@astrojs/react";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "astro/config";
import bigfaceLight from "./src/shiki/bigface-light.json" with { type: "json" };

// Wrap every rendered markdown table in a horizontally scrollable container
// (SSR output, no JS) so wide tables scroll inside the page instead of
// widening it. The page itself never scrolls sideways. Astro 7 renders
// Markdown through the Sätteri processor; legacy rehypePlugins would
// require @astrojs/markdown-remark, so this is a Sätteri hast visitor.
const tableWrapPlugin = {
  name: "table-wrap",
  element: {
    filter: ["table"],
    visit(node, ctx) {
      ctx.wrapNode(node, {
        type: "element",
        tagName: "div",
        properties: { className: ["table-wrap"] },
        children: [],
      });
    },
  },
};

export default defineConfig({
  site: "https://oir.qqntt.com",
  trailingSlash: "always",
  build: { format: "directory" },
  integrations: [react()],
  markdown: {
    processor: satteri({ hastPlugins: [tableWrapPlugin] }),
    shikiConfig: { theme: bigfaceLight },
  },
  vite: {
    plugins: [tailwindcss()],
  },
});
