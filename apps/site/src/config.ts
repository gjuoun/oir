import { type SectionKey, sectionKeys, type UiCopy, ui } from "./i18n";

export interface NavLink {
  label: string;
  href: string;
}

/** The single file to edit when you rename the site or point it at your own repository. */
export const site = {
  name: "oir",
  tagline: ui.zh.tagline,
  description: ui.zh.description,
  repo: "https://github.com/gjuoun/oir",
  nav: ui.zh.nav as NavLink[],
  /** Chapter order for the docs sidebar and /docs/ index; the single source of truth. */
  sections: sectionKeys,
};

export type { SectionKey, UiCopy };
