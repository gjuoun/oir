export type Lang = "zh" | "en";

export interface LanguageMeta {
  htmlLang: string;
  label: string;
}

/** Supported site languages; zh is unprefixed, en lives under /en/. */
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

export interface HomeStat {
  value: string;
  label: string;
  detail: string;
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
  statsHeading: string;
  stats: HomeStat[];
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
  copy: string;
  copied: string;
  copyCode: string;
  footerSource: string;
  home: HomeCopy;
  docsIndex: DocsIndexCopy;
}

const zhStats: HomeStat[] = [
  { value: "4.6 MB", label: "release 单二进制", detail: "4,591,536 B（strip 后）" },
  {
    value: "12.1 MB",
    label: "RSS 中位",
    detail: "vs pi-headless 184.8 MB（15.3×，e2e 报告）",
  },
  { value: "260 tests", label: "cargo test", detail: "bash scripts/check.sh test" },
  {
    value: "4 家 wire API",
    label: "wire API",
    detail: "Anthropic / Completions / Responses / Gemini · crates/oir/src/kernel/wire",
  },
];

const zhHighlights: HomeHighlight[] = [
  {
    title: "单二进制",
    body: "cargo build --release 产出 strip 后的单个二进制，无运行时依赖。",
    links: [{ label: "快速开始", href: "/docs/getting-started/" }],
  },
  {
    title: "4 内建工具 + codemode + MCP",
    body: "read / write / edit / bash 与后台 process；codemode 在 rquickjs 沙箱内运行 async JavaScript，每次内层调用单独过权限 gate；MCP 工具以 mcp__<server>__<tool> 暴露。",
    links: [
      { label: "内建工具", href: "/docs/tools/" },
      { label: "codemode", href: "/docs/codemode/" },
      { label: "MCP", href: "/docs/mcp/" },
    ],
  },
  {
    title: "权限 gate 与 hooks",
    body: "deny > ask > allow 规则覆盖权限模式，六个生命周期 hook 可阻断或改写工具调用。",
    links: [
      { label: "权限", href: "/docs/permissions/" },
      { label: "Hooks", href: "/docs/hooks/" },
    ],
  },
  {
    title: "事件溯源 store",
    body: "SQLite 事件树保存每个 Turn；set_head 只移动 head（分支原语），从不删除事件；--no-save 使用内存库。",
    links: [{ label: "会话与事件存储", href: "/docs/sessions/" }],
  },
];

const enStats: HomeStat[] = [
  { value: "4.6 MB", label: "release single binary", detail: "4,591,536 B (stripped)" },
  { value: "12.1 MB", label: "median RSS", detail: "vs pi-headless 184.8 MB (15.3×, e2e report)" },
  { value: "260 tests", label: "cargo test", detail: "bash scripts/check.sh test" },
  {
    value: "4 wire APIs",
    label: "wire APIs",
    detail: "Anthropic / Completions / Responses / Gemini · crates/oir/src/kernel/wire",
  },
];

const enHighlights: HomeHighlight[] = [
  {
    title: "Single binary",
    body: "cargo build --release produces a single stripped binary with no runtime dependencies.",
    links: [{ label: "Quick start", href: "/docs/getting-started/" }],
  },
  {
    title: "4 built-in tools + codemode + MCP",
    body: "read / write / edit / bash plus background process; codemode runs async JavaScript inside an rquickjs sandbox with a separate permission gate on every inner call; MCP tools are exposed as mcp__<server>__<tool>.",
    links: [
      { label: "Built-in tools", href: "/docs/tools/" },
      { label: "codemode", href: "/docs/codemode/" },
      { label: "MCP", href: "/docs/mcp/" },
    ],
  },
  {
    title: "Permission gate and hooks",
    body: "deny > ask > allow rules override the permission mode, and six lifecycle hooks can block or rewrite tool calls.",
    links: [
      { label: "Permissions", href: "/docs/permissions/" },
      { label: "Hooks", href: "/docs/hooks/" },
    ],
  },
  {
    title: "Event-sourced store",
    body: "A SQLite event tree keeps every Turn; set_head only moves the head (the branching primitive) and never deletes events; --no-save uses an in-memory database.",
    links: [{ label: "Sessions and event store", href: "/docs/sessions/" }],
  },
];

export const ui: Record<Lang, UiCopy> = {
  zh: {
    tagline: "oi 的 Rust 原生复刻 / 单二进制 coding agent",
    description: "oir 官方文档站：快速开始、运行时、能力与配置权限。",
    nav: [{ label: "文档", href: "/docs/" }],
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
    copy: "复制",
    copied: "已复制",
    copyCode: "复制代码",
    footerSource: "源码",
    home: {
      eyebrow: "Rust-native coding agent runtime",
      lead: "一个 4.6 MB 的单二进制：4 个内建工具 + codemode 沙箱 + MCP，配权限 gate、hooks、skills 与 commands。",
      primaryCta: "快速开始",
      repoCta: "GitHub 仓库",
      statsHeading: "数字",
      stats: zhStats,
      quickStartHeading: "快速开始",
      quickStartCode: `cargo build --release\nOIR_CONFIG_DIR=~/.config/oir oir -p "总结这个仓库的布局"`,
      quickStartNote: {
        before: "需要本机 Rust 工具链；完整说明见 ",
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
    tagline: "A Rust-native reimplementation of oi / a single-binary coding agent",
    description:
      "The official oir documentation site: quick start, runtime, capabilities, and configuration & permissions.",
    nav: [{ label: "Docs", href: "/en/docs/" }],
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
    copy: "Copy",
    copied: "Copied",
    copyCode: "Copy code",
    footerSource: "Source",
    home: {
      eyebrow: "Rust-native coding agent runtime",
      lead: "A single 4.6 MB binary: 4 built-in tools + a codemode sandbox + MCP, with a permission gate, hooks, skills and commands.",
      primaryCta: "Quick start",
      repoCta: "GitHub repository",
      statsHeading: "Numbers",
      stats: enStats,
      quickStartHeading: "Quick start",
      quickStartCode: `cargo build --release\nOIR_CONFIG_DIR=~/.config/oir oir -p "Summarize the layout of this repository"`,
      quickStartNote: {
        before: "Requires a local Rust toolchain; see ",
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

/** Strip the /en prefix so every path maps to its canonical (zh) form. */
export function canonicalPath(path: string): string {
  if (path === "/en" || path === "/en/") return "/";
  if (path.startsWith("/en/")) return path.slice(3);
  return path;
}

export function localizePath(path: string, lang: Lang): string {
  const canonical = canonicalPath(path);
  if (lang === "zh") return canonical;
  return canonical === "/" ? "/en/" : `/en${canonical}`;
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
