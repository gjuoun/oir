export interface NavLink {
  label: string;
  href: string;
}

/** The single file to edit when you rename the site or point it at your own repository. */
export const site = {
  name: "oir",
  tagline: "oi 的 Rust 原生复刻 / 单二进制 coding agent",
  description: "oir 官方文档站：快速开始、运行时、能力与配置权限。",
  repo: "https://github.com/gjuoun/oir",
  nav: [{ label: "文档", href: "/docs/" }] as NavLink[],
  /** Chapter order for the docs sidebar and /docs/ index; the single source of truth. */
  sections: ["开始", "运行时", "能力", "配置与权限"] as const,
};
