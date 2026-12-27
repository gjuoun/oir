import { satteri } from "@astrojs/markdown-satteri";
import react from "@astrojs/react";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "astro/config";
import bigfaceDark from "./src/shiki/bigface-dark.json" with { type: "json" };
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

function readCodeLanguage(node) {
  const dataLang = node.properties?.dataLanguage;
  if (typeof dataLang === "string" && dataLang.trim() !== "") return dataLang.trim();
  const code = Array.isArray(node.children)
    ? node.children.find((child) => child?.type === "element" && child.tagName === "code")
    : undefined;
  const classes = code?.properties?.className;
  const list = Array.isArray(classes) ? classes : typeof classes === "string" ? [classes] : [];
  for (const cls of list) {
    if (typeof cls === "string" && cls.startsWith("language-")) {
      return cls.slice("language-".length).trim();
    }
  }
  return "";
}

// Wrap explicitly tagged code blocks (json, bash, ts, ...) with a quiet
// non-selectable language label bar (zero JS, no overlapping copy button).
const codeFramePlugin = {
  name: "code-frame",
  element: {
    filter: ["pre"],
    visit(node, ctx) {
      const lang = readCodeLanguage(node).toLowerCase();
      if (!lang || lang === "plaintext" || lang === "text" || lang === "txt") return;
      ctx.wrapNode(node, {
        type: "element",
        tagName: "div",
        properties: { className: ["code-frame"], dataLanguage: lang },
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
    processor: satteri({ hastPlugins: [tableWrapPlugin, codeFramePlugin] }),
    shikiConfig: {
      themes: {
        light: bigfaceLight,
        dark: bigfaceDark,
      },
      defaultColor: false,
    },
  },
  vite: {
    plugins: [tailwindcss()],
  },
});
