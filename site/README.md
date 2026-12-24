# oir 文档站

oir 的成品官网（`site/`）：Astro 7 + Tailwind v4 静态文档站，Bigface Light 纸质主题，无暗色模式、无运行时主题切换。调色板来自 Bigface Light，代码高亮用配套的 Shiki 主题，chrome 是纯 Astro + vendored 的 Bigface 按钮组件。

模板拷自 [bigface-theme](https://github.com/gjuoun/bigface-theme) 的 `templates/astro`；所有借用的资源都 vendored 在 `src/` 下，不依赖 bigface-theme 工作区。

## 本地运行

```bash
cd site
bun install
bun run dev      # 本地开发服务器
bun run build    # 静态输出到 dist/
bun run preview  # 预览 dist/
```

其它脚本：`bun run typecheck`（`astro check`）与 `bun run lint`（`biome check .`）。

## 文档页面

`src/content/docs/` 下的 Markdown 文件自动成为文档页：路径即 URL，例如 `src/content/docs/tools.md` 对应 `/docs/tools/`。文档按四章组织，章序由 `src/config.ts` 的 `sections` 决定：

1. **开始**（`section: 开始`）— `getting-started` 快速开始
2. **运行时**（`section: 运行时`）— `architecture` 架构概览、`sessions` 会话与事件存储、`models` 模型与 Provider
3. **能力**（`section: 能力`）— `tools` 内建工具、`codemode`、`subagents`、`mcp`、`prompts`（commands 与 skills）、`hooks`
4. **配置与权限**（`section: 配置与权限`）— `configuration` 配置指南、`permissions` 权限、`cli` CLI 参考

`/docs/` 是文档索引页。侧边栏在桌面端按章分组（组内按 `order`），窄屏（`<768px`）在文章顶部显示折叠目录 `<details>`；每页有 `文档 / <章> / <页>` 面包屑与按全局 `order` 的上一页 / 下一页链接。`h2` / `h3` 标题自动生成右侧目录。

```markdown
---

title: 页面标题
description: 一句话描述。
order: 2
section: 运行时
---

# 页面标题

正文。`h2` 与 `h3` 标题会进入右侧目录。
```

`title`、`description`、`order` 与 `section` 由 `src/content.config.ts` 的 schema 要求；`section` 必须是 `src/config.ts` 的 `sections` 四章之一，拼错会让 build 直接失败。

## 改站点配置

改 `src/config.ts`：站点名、tagline、描述、仓库链接、顶栏导航与章节顺序 `sections` 都在这一处。

## 换调色板

颜色值只存在于 `src/styles/bigface/tokens.css`；改 `--bf-*` 变量即可全站换肤，`src/styles/bigface/theme.css` 只映射 token 名（shadcn 语义变量、`font-code`），不含颜色。`src/shiki/bigface-light.json` 是独立的 JSON Shiki 主题，换调色板时同步更新其中的 hex 值。

## Vendored 文件

| 路径                                   | 来源                                                                                       | 许可                      |
| -------------------------------------- | ------------------------------------------------------------------------------------------ | ------------------------- |
| `src/styles/bigface/tokens.css`        | bigface-theme `palette/bigface-light.json`（经 `packages/ui/scripts/gen-tokens.ts`）       | MITNC-1.0                 |
| `src/styles/bigface/theme.css`         | bigface-theme `packages/ui/src/styles/theme.css`（原样）                                   | MITNC-1.0                 |
| `src/styles/bigface/reset-palette.css` | bigface-theme `site/src/styles/reset-palette.css`                                          | MITNC-1.0                 |
| `src/styles/bigface/LICENSE`           | bigface-theme `packages/ui/LICENSE`                                                        | MITNC-1.0                 |
| `src/shiki/bigface-light.json`         | 派生自 Bigface Light `palette/bigface-light.json` 的 `.syntax`（见 `src/shiki/NOTICE.md`） | MITNC-1.0                 |
| `src/components/ui/button.tsx`         | bigface-theme `packages/ui/src/components/ui/button.tsx`                                   | MITNC-1.0                 |
| `src/components/bg/button.tsx`         | bigface-theme `packages/ui/src/components/bg/button.tsx`                                   | MITNC-1.0                 |
| `src/lib/utils.ts`                     | bigface-theme `packages/ui/src/lib/utils.ts`                                               | MITNC-1.0                 |
| Recursive 字体                         | 运行时从 Google Fonts 加载                                                                 | SIL Open Font License 1.1 |

站点自身许可见 `LICENSE`。
