import { defineCollection, z } from "astro:content";
import { glob } from "astro/loaders";
import { site } from "./config";

const docs = defineCollection({
  loader: glob({ pattern: "*.md", base: "./src/content/docs" }),
  schema: z.object({
    title: z.string(),
    description: z.string(),
    order: z.number(),
    section: z.enum(site.sections),
  }),
});

const docsEn = defineCollection({
  loader: glob({ pattern: "*.md", base: "./src/content/docs/en" }),
  schema: z.object({
    title: z.string(),
    description: z.string(),
    order: z.number(),
    section: z.enum(site.sections),
  }),
});

export const collections = { docs, docsEn };
