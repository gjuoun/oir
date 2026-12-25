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
export const sectionKeys = ["start", "runtime", "capabilities", "config"] as const;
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
    body: "read / write / edit / bash 与后台 process；codemode 在独立 JavaScript 沙箱内运行 async JavaScript，每次内层调用单独过权限决策；MCP 工具以 mcp__<server>__<tool> 暴露。",
    links: [
      { label: "内建工具", href: "/docs/tools/" },
      { label: "codemode", href: "/docs/codemode/" },
      { label: "MCP", href: "/docs/mcp/" },
    ],
  },
  {
    title: "权限决策与 hooks",
    body: "deny > ask > allow 规则覆盖权限模式，生命周期 hook 可阻断或改写工具调用。",
    links: [
      { label: "权限", href: "/docs/permissions/" },
      { label: "Hooks", href: "/docs/hooks/" },
    ],
  },
  {
    title: "事件溯源 store",
    body: "SQLite 事件树保存每个 Turn；分支只移动 head，从不删除事件；--no-save 使用内存库。",
    links: [{ label: "会话与事件存储", href: "/docs/sessions/" }],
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
    body: "read / write / edit / bash plus background process; codemode runs async JavaScript inside a standalone JavaScript sandbox with a separate permission decision on every inner call; MCP tools are exposed as mcp__<server>__<tool>.",
    links: [
      { label: "Built-in tools", href: "/docs/tools/" },
      { label: "codemode", href: "/docs/codemode/" },
      { label: "MCP", href: "/docs/mcp/" },
    ],
  },
  {
    title: "Permission decisions and hooks",
    body: "deny > ask > allow rules override the permission mode, and lifecycle hooks can block or rewrite tool calls.",
    links: [
      { label: "Permissions", href: "/docs/permissions/" },
      { label: "Hooks", href: "/docs/hooks/" },
    ],
  },
  {
    title: "Event-sourced store",
    body: "A SQLite event tree keeps every Turn; branching only moves the head and never deletes events; --no-save uses an in-memory database.",
    links: [{ label: "Sessions and event store", href: "/docs/sessions/" }],
  },
];

export const ui: Record<Lang, UiCopy> = {
  zh: {
    tagline: "好用易用的 print mode coding agent",
    description: "oir 官方文档站：快速开始、运行时、能力与配置权限。",
    nav: [{ label: "文档", href: "/zh/docs/" }],
    switchLanguage: "切换语言",
    sections: {
      start: "开始",
      runtime: "运行时",
      capabilities: "能力",
      config: "配置与权限",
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
      lead: "装好即用的小型单二进制：内建工具 + codemode 沙箱 + MCP，配权限 gate、hooks、skills 与 commands。",
      primaryCta: "快速开始",
      repoCta: "GitHub 仓库",
      quickStartHeading: "快速开始",
      quickStartCode: `curl -fsSL https://oir.qqntt.com/install.sh | sh\nOIR_CONFIG_DIR=~/.config/oir oir -p "总结这个仓库的布局"`,
      quickStartNote: {
        before: "无需 Rust 工具链；完整说明见 ",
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
      description: "oir 文档索引：开始、运行时、能力与配置权限四章。",
      intro: "oir 文档按四章组织：开始 → 运行时 → 能力 → 配置与权限。",
    },
  },
  en: {
    tagline: "An easy-to-use coding agent for the print mode.",
    description:
      "The official oir documentation site: quick start, runtime, capabilities, and configuration & permissions.",
    nav: [{ label: "Docs", href: "/docs/" }],
    switchLanguage: "Switch language",
    sections: {
      start: "Start",
      runtime: "Runtime",
      capabilities: "Capabilities",
      config: "Configuration & permissions",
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
      lead: "A small single binary, ready out of the box: built-in tools + a codemode sandbox + MCP, with a permission gate, hooks, skills and commands.",
      primaryCta: "Quick start",
      repoCta: "GitHub repository",
      quickStartHeading: "Quick start",
      quickStartCode: `curl -fsSL https://oir.qqntt.com/install.sh | sh\nOIR_CONFIG_DIR=~/.config/oir oir -p "Summarize the layout of this repository"`,
      quickStartNote: {
        before: "No Rust toolchain needed; see ",
        linkOne: "Quick start",
        joiner: " and ",
        linkTwo: "Configuration",
        after: " for the full guide.",
      },
      highlightsHeading: "Highlights",
      highlights: enHighlights,
    },
    docsIndex: {
      title: "Docs",
      description:
        "oir docs index: four chapters — Start, Runtime, Capabilities, and Configuration & permissions.",
      intro:
        "The oir docs are organized into four chapters: Start → Runtime → Capabilities → Configuration & permissions.",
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
