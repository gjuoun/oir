export type Lang = "zh" | "en";

export interface LanguageMeta {
  htmlLang: string;
  label: string;
}

/** Supported site languages; en is unprefixed, zh lives under /zh/. */
export const languages: Record<Lang, LanguageMeta> = {
  zh: { htmlLang: "zh-CN", label: "中文" },
  en: { htmlLang: "en", label: "English" },
};

/** Stable keys shared by frontmatter, the zod enum, and sidebar ordering. */
export const sectionKeys = ["start", "capabilities", "config", "internals"] as const;
export type SectionKey = (typeof sectionKeys)[number];

export interface NavItem {
  label: string;
  href: string;
}

export interface HomeHighlight {
  title: string;
  body: string;
  links: NavItem[];
}

export interface HomeCopy {
  eyebrow: string;
  lead: string;
  primaryCta: string;
  repoCta: string;
  quickStartHeading: string;
  quickStartCode: string;
  quickStartOutput: string;
  quickStartNote: {
    before: string;
    linkOne: string;
    joiner: string;
    linkTwo: string;
    after: string;
  };
  highlightsHeading: string;
  highlights: HomeHighlight[];
}

export interface DocsIndexCopy {
  title: string;
  description: string;
  intro: string;
}

export interface UiCopy {
  tagline: string;
  description: string;
  nav: NavItem[];
  switchLanguage: string;
  switchTheme: string;
  skipToContent: string;
  sections: Record<SectionKey, string>;
  docsTitle: string;
  breadcrumbAria: string;
  docTocSummary: string;
  tocTitle: string;
  sidebarAria: string;
  prevLabel: string;
  nextLabel: string;
  prevNextAria: string;
  copyCode: string;
  copied: string;
  footerSource: string;
  home: HomeCopy;
  docsIndex: DocsIndexCopy;
}

const zhHighlights: HomeHighlight[] = [
  {
    title: "轻量单二进制",
    body: "Rust 单二进制，无运行时依赖。v0.0.2 体积：macOS arm64 约 2.7 MB、Linux x64 约 3.9 MB、Windows x64 约 3.5 MB；空闲 RSS 约 2 MB，启动快。",
    links: [{ label: "快速开始", href: "/docs/getting-started/" }],
  },
  {
    title: "为 print mode 而生",
    body: "一次性 `-p/--print` 面向脚本、agent 与管道：支持 `--output-format text|json|stream-json`、`--prompt-file` 与清晰退出码；内建工具 + codemode + MCP 开箱可用。",
    links: [
      { label: "CLI 参考", href: "/docs/cli/" },
      { label: "内建工具", href: "/docs/tools/" },
      { label: "codemode", href: "/docs/codemode/" },
      { label: "MCP", href: "/docs/mcp/" },
    ],
  },
  {
    title: "Swarm 蜂群",
    body: "`agent_prompt` / `agent_steer` / `agent_kill` 调度后台子 agent：内置 `worker` 与 `agents/*.md` 模板、`fresh` / `fork` 上下文、默认并行上限 `subagent_max_parallel: 20`，报告回到父会话。",
    links: [{ label: "Swarm 蜂群", href: "/docs/subagents/" }],
  },
  {
    title: "路线图（计划中）",
    body: "尚未实现，仅供方向参考：用完即丢（计划中）与 Peer（把外部 coding-agent harness 当持久协作者调用，计划中）。",
    links: [{ label: "路线图", href: "/docs/roadmap/" }],
  },
];

const enHighlights: HomeHighlight[] = [
  {
    title: "Lightweight single binary",
    body: "A single Rust binary with no runtime dependencies. v0.0.2 sizes: macOS arm64 ~2.7 MB, Linux x64 ~3.9 MB, Windows x64 ~3.5 MB; idle RSS ~2 MB and fast startup.",
    links: [{ label: "Quick start", href: "/docs/getting-started/" }],
  },
  {
    title: "Built for print mode",
    body: "One-shot `-p/--print` for scripts, agents, and pipes: `--output-format text|json|stream-json`, `--prompt-file`, and predictable exit codes, with built-in tools, codemode, and MCP ready out of the box.",
    links: [
      { label: "CLI reference", href: "/docs/cli/" },
      { label: "Built-in tools", href: "/docs/tools/" },
      { label: "codemode", href: "/docs/codemode/" },
      { label: "MCP", href: "/docs/mcp/" },
    ],
  },
  {
    title: "Swarm",
    body: "`agent_prompt` / `agent_steer` / `agent_kill` orchestrate background subagents: built-in `worker` plus `agents/*.md` presets, `fresh` / `fork` context, `subagent_max_parallel` (default 20), and reports back to the parent session.",
    links: [{ label: "Swarm", href: "/docs/subagents/" }],
  },
  {
    title: "Roadmap (Planned)",
    body: "Not yet implemented: throwaway runs (Planned) and Peer — calling external coding-agent harnesses as persistent collaborators (Planned).",
    links: [{ label: "Roadmap", href: "/docs/roadmap/" }],
  },
];

export const ui: Record<Lang, UiCopy> = {
  zh: {
    tagline: "轻量、为 print mode 而生的 coding agent",
    description: "oir 官方文档站：轻量 Rust 单二进制、print mode、Swarm 蜂群、配置、原理与路线图。",
    nav: [{ label: "文档", href: "/zh/docs/" }],
    switchLanguage: "切换语言",
    switchTheme: "切换明暗主题",
    skipToContent: "跳到正文",
    sections: {
      start: "开始",
      capabilities: "能力",
      config: "配置",
      internals: "原理",
    },
    docsTitle: "文档",
    breadcrumbAria: "面包屑",
    docTocSummary: "文档目录",
    tocTitle: "本页目录",
    sidebarAria: "文档导航",
    prevLabel: "上一页",
    nextLabel: "下一页",
    prevNextAria: "上一页与下一页",
    copyCode: "复制代码",
    copied: "已复制",
    footerSource: "源码",
    home: {
      eyebrow: "Rust 单二进制 · 为 print mode 而生",
      lead: "约 2.7–3.9 MB 零依赖二进制、约 2 MB 空闲 RSS、启动即跑。一次性 -p/--print 面向脚本、agent 与管道，内置 codemode、MCP 与 Swarm 蜂群。",
      primaryCta: "快速开始",
      repoCta: "GitHub 仓库",
      quickStartHeading: "print mode",
      quickStartCode: `oir -p "总结这个仓库的布局"`,
      quickStartOutput: [
        "小型 Rust 项目，包含主 crate 与文档站。",
        "工作区干净，无未提交改动。",
      ].join("\n"),
      quickStartNote: {
        before: "用 `-p/--print` 跑一次即退出；不带 `-p` 进入交互循环。详见 ",
        linkOne: "快速开始",
        joiner: " 与 ",
        linkTwo: "配置",
        after: "。",
      },
      highlightsHeading: "特性亮点",
      highlights: zhHighlights,
    },
    docsIndex: {
      title: "文档",
      description: "oir 文档索引：开始、能力、配置与原理四章（含路线图）。",
      intro:
        "oir 文档按四章组织：开始\u00a0→\u00a0能力\u00a0→\u00a0配置\u00a0→\u00a0原理（含路线图）。",
    },
  },
  en: {
    tagline: "A lightweight coding agent built for print mode.",
    description:
      "The official oir documentation site: lightweight Rust binary, print mode, Swarm, configuration, internals, and roadmap.",
    nav: [{ label: "Docs", href: "/docs/" }],
    switchLanguage: "Switch language",
    switchTheme: "Toggle color theme",
    skipToContent: "Skip to content",
    sections: {
      start: "Start",
      capabilities: "Capabilities",
      config: "Configuration",
      internals: "Internals",
    },
    docsTitle: "Docs",
    breadcrumbAria: "Breadcrumb",
    docTocSummary: "Contents",
    tocTitle: "On this page",
    sidebarAria: "Documentation navigation",
    prevLabel: "Previous",
    nextLabel: "Next",
    prevNextAria: "Previous and next",
    copyCode: "Copy code",
    copied: "Copied",
    footerSource: "Source",
    home: {
      eyebrow: "Lightweight Rust binary · Built for print mode",
      lead: "A ~2.7–3.9 MB single binary with zero runtime dependencies, ~2 MB idle RSS, and fast startup. Built for one-shot -p/--print in scripts, agents, and pipes, with codemode, MCP, and Swarm built in.",
      primaryCta: "Quick start",
      repoCta: "GitHub repository",
      quickStartHeading: "print mode",
      quickStartCode: `oir -p "summarize this repository"`,
      quickStartOutput: [
        "Small Rust project with the main crate and a docs site.",
        "Working tree is clean, no uncommitted changes.",
      ].join("\n"),
      quickStartNote: {
        before: "Run once and exit with `-p/--print`; omit `-p` for the interactive loop. See ",
        linkOne: "Quick start",
        joiner: " and ",
        linkTwo: "Configuration",
        after: ".",
      },
      highlightsHeading: "Highlights",
      highlights: enHighlights,
    },
    docsIndex: {
      title: "Docs",
      description:
        "oir docs index: four chapters — Start, Capabilities, Configuration, and Internals (including Roadmap).",
      intro:
        "The oir docs are organized into four chapters: Start\u00a0→\u00a0Capabilities\u00a0→\u00a0Configuration\u00a0→\u00a0Internals (including Roadmap).",
    },
  },
};

export function otherLang(lang: Lang): Lang {
  return lang === "zh" ? "en" : "zh";
}

/** Strip the /zh prefix so every path maps to its canonical (en) form. */
export function canonicalPath(path: string): string {
  if (path === "/zh" || path === "/zh/") return "/";
  if (path.startsWith("/zh/")) return path.slice(3);
  return path;
}

export function localizePath(path: string, lang: Lang): string {
  const canonical = canonicalPath(path);
  if (lang === "en") return canonical;
  return canonical === "/" ? "/zh/" : `/zh${canonical}`;
}

export function counterpartPath(path: string, lang: Lang): string {
  return localizePath(path, otherLang(lang));
}

export function homeHref(lang: Lang): string {
  return localizePath("/", lang);
}

export function docsIndexHref(lang: Lang): string {
  return localizePath("/docs/", lang);
}

export function docHref(lang: Lang, slug: string): string {
  return localizePath(`/docs/${slug}/`, lang);
}
