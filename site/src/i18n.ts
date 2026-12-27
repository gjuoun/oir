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
    title: "单二进制",
    body: "curl 安装脚本会安装 strip 后的单个二进制，无运行时依赖。",
    links: [{ label: "快速开始", href: "/docs/getting-started/" }],
  },
  {
    title: "内建工具 + codemode + MCP",
    body: "`read` / `media_read` / `write` / `edit` / `bash` 与后台 process；codemode 在独立 JavaScript 沙箱内运行 async JavaScript，每次内层调用直接分发执行（无权限 gate）；MCP 工具以 `mcp__<server>__<tool>` 暴露。",
    links: [
      { label: "内建工具", href: "/docs/tools/" },
      { label: "codemode", href: "/docs/codemode/" },
      { label: "MCP", href: "/docs/mcp/" },
    ],
  },
  {
    title: "子 agent",
    body: "`agent_prompt` / `agent_steer` / `agent_kill` 按模板（preset）派后台子 agent：内置 `worker`，也可用 `agents/*.md` 自定义；并行受 `subagent_max_parallel` 限流，报告以 `agent_report` 回到父会话。",
    links: [{ label: "子 agent", href: "/docs/subagents/" }],
  },
  {
    title: "事件溯源 store",
    body: "SQLite 事件树保存每个 Turn；分支只移动 head，从不删除事件。",
    links: [{ label: "工作原理", href: "/docs/architecture/" }],
  },
];

const enHighlights: HomeHighlight[] = [
  {
    title: "Single binary",
    body: "The curl installer installs a single stripped binary with no runtime dependencies.",
    links: [{ label: "Quick start", href: "/docs/getting-started/" }],
  },
  {
    title: "Built-in tools + codemode + MCP",
    body: "`read` / `media_read` / `write` / `edit` / `bash` plus background process; codemode runs async JavaScript inside a standalone JavaScript sandbox with every inner call dispatching directly (no permission gate); MCP tools are exposed as `mcp__<server>__<tool>`.",
    links: [
      { label: "Built-in tools", href: "/docs/tools/" },
      { label: "codemode", href: "/docs/codemode/" },
      { label: "MCP", href: "/docs/mcp/" },
    ],
  },
  {
    title: "Subagents",
    body: "`agent_prompt` / `agent_steer` / `agent_kill` start background subagents from a template (preset): built-in `worker`, or custom `agents/*.md`; parallelism is capped by `subagent_max_parallel` and reports come back as `agent_report`.",
    links: [{ label: "Subagents", href: "/docs/subagents/" }],
  },
  {
    title: "Event-sourced store",
    body: "A SQLite event tree keeps every Turn; branching only moves the head and never deletes events.",
    links: [{ label: "How it works", href: "/docs/architecture/" }],
  },
];

export const ui: Record<Lang, UiCopy> = {
  zh: {
    tagline: "好用易用的 global mode coding agent",
    description: "oir 官方文档站：快速开始、能力、配置与原理。",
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
      eyebrow: "Rust-native coding agent runtime",
      lead: "装好即用的小型单二进制：内建工具 + codemode 沙箱 + MCP。",
      primaryCta: "快速开始",
      repoCta: "GitHub 仓库",
      quickStartHeading: "全局模式",
      quickStartCode: `oir -g "what's the status of this repository"`,
      quickStartOutput: [
        "分支：main（与 origin 同步）",
        "工作区：干净，无未跟踪文件。",
        "最近提交：",
        "  38bb378 feat(cli): 首次运行引导",
        "  fb9a6e3 site: 新增 subagents 亮点卡片",
        "  a380d65 docs: 移除 hooks 文档",
        "下一步：可直接建新分支开始修改。",
      ].join("\n"),
      quickStartNote: {
        before:
          "默认是目录模式：每个目录一个 session（自动建、复用）；`-g` 进入 global 模式：跨目录共享一个 session，换目录会加一条提示（`--new` 重置）。详见 ",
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
      description: "oir 文档索引：开始、能力、配置与原理四章。",
      intro: "oir 文档按四章组织：开始\u00a0→\u00a0能力\u00a0→\u00a0配置\u00a0→\u00a0原理。",
    },
  },
  en: {
    tagline: "An easy-to-use coding agent in global mode.",
    description:
      "The official oir documentation site: quick start, capabilities, configuration, and internals.",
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
      eyebrow: "Rust-native coding agent runtime",
      lead: "A small single binary, ready out of the box: built-in tools + a codemode sandbox + MCP.",
      primaryCta: "Quick start",
      repoCta: "GitHub repository",
      quickStartHeading: "Global mode",
      quickStartCode: `oir -g "what's the status of this repository"`,
      quickStartOutput: [
        "Branch: main (up to date with origin)",
        "Working tree: clean, no untracked files.",
        "Recent commits:",
        "  38bb378 feat(cli): first-run onboarding",
        "  fb9a6e3 site: subagents highlight card",
        "  a380d65 docs: drop hooks from docs",
        "Next: start a new branch for your edits.",
      ].join("\n"),
      quickStartNote: {
        before:
          "The default is directory mode: one session per directory, auto-created and reused. `-g` switches to global mode: one shared session across directories, with a notice added on directory change (`--new` resets). See ",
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
        "oir docs index: four chapters — Start, Capabilities, Configuration, and Internals.",
      intro:
        "The oir docs are organized into four chapters: Start\u00a0→\u00a0Capabilities\u00a0→\u00a0Configuration\u00a0→\u00a0Internals.",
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
