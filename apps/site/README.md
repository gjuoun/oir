# oir 文档站

oir 的成品官网（`apps/site/`，bun workspace 成员）：Astro 7 + Tailwind v4 静态文档站，Bigface Light 纸质主题（默认浅色）＋深色主题（`src/layouts/DocsLayout.astro` 的 theme-init 脚本、`src/components/Topbar.astro` 的切换按钮与 `src/styles/bigface/tokens.css` 的 `.dark` 变量）。调色板来自 Bigface Light，代码高亮用配套的浅/深两套 Shiki 主题，chrome 是纯 Astro + vendored 的 Bigface 按钮组件。

模板拷自 [bigface-theme](https://github.com/gjuoun/bigface-theme) 的 `templates/astro`；所有借用的资源都 vendored 在 `src/` 下，不依赖 bigface-theme 工作区。

## 本地运行

```bash
cd ../..          # workspace 根目录安装（root bun.lock 覆盖所有成员）
bun install
cd apps/site
bun run dev      # 本地开发服务器
bun run build    # 静态输出到 dist/
bun run preview  # 预览 dist/
```

其它脚本：`bun run typecheck`（`astro check`）、`bun run lint`（`biome check .`）与 `bun run schema:check`（校验文档中的 `config.json` 示例与 JSON Schema）。

## 文档页面

英文文档在 `src/content/docs/en/`（无前缀，如 `/docs/tools/`），中文文档在 `src/content/docs/`（`/zh/docs/tools/`）。两套页面一一对应，按五章组织，章序由 `src/i18n.ts` 的 `sectionKeys`（经 `src/config.ts` 导出为 `sections`）决定：

1. **开始**（`section: start`）— `getting-started` 快速开始
2. **能力**（`section: capabilities`）— `tools` 内建工具、`codemode` codemode 沙箱、`subagents` 子 Agent、`mcp` MCP
3. **Peer**（`section: peer`）— `peers` Peer 同事、`peer-templates` Peer 模板
4. **配置**（`section: config`）— `models` 模型与 Provider、`config-location` 配置目录与 Schema、`configuration` 配置指南、`cli` CLI 参考
5. **原理**（`section: internals`）— `architecture` 工作原理、`roadmap` 路线图（计划中）

`/docs/`（英文）与 `/zh/docs/`（中文）是文档索引页。侧边栏在桌面端按章分组（组内按 `order`），窄屏（`<768px`）在文章顶部显示折叠目录 `<details>`；每页有 `文档 / <章> / <页>` 面包屑与按全局 `order` 的上一页 / 下一页链接。`h2` / `h3` 标题自动生成右侧目录。

```markdown
---

title: 页面标题
description: 一句话描述。
order: 12
section: internals
---

# 页面标题

正文。`h2` 与 `h3` 标题会进入右侧目录。
```

`title`、`description`、`order` 与 `section` 由 `src/content.config.ts` 的 schema 要求；`section` 必须是 `src/i18n.ts` 的 `sectionKeys` 五章之一，拼错会让 build 直接失败。

## 改站点配置与文案

站点名与仓库链接在 `src/config.ts`；首页 hero、demo、亮点与双语 UI 文案在 `src/i18n.ts`。

## 换调色板

颜色值只存在于 `src/styles/bigface/tokens.css`；改 `--bf-*` 变量即可全站换肤，`src/styles/bigface/theme.css` 只映射 token 名（shadcn 语义变量、`font-code`），不含颜色。`src/shiki/bigface-light.json` 与 `src/shiki/bigface-dark.json` 是独立的 JSON Shiki 主题，换调色板时同步更新其中的 hex 值。

## Vendored 文件

| 路径                                   | 来源                                                                                       | 许可                                                             |
| -------------------------------------- | ------------------------------------------------------------------------------------------ | ---------------------------------------------------------------- |
| `src/styles/bigface/tokens.css`        | bigface-theme `palette/bigface-light.json`（经 `packages/ui/scripts/gen-tokens.ts`）       | MITNC-1.0                                                        |
| `src/styles/bigface/theme.css`         | bigface-theme `packages/ui/src/styles/theme.css`（原样）                                   | MITNC-1.0                                                        |
| `src/styles/bigface/reset-palette.css` | bigface-theme `site/src/styles/reset-palette.css`                                          | MITNC-1.0                                                        |
| `src/styles/bigface/LICENSE`           | bigface-theme `packages/ui/LICENSE`                                                        | MITNC-1.0                                                        |
| `src/shiki/bigface-light.json`         | 派生自 Bigface Light `palette/bigface-light.json` 的 `.syntax`（见 `src/shiki/NOTICE.md`） | MITNC-1.0                                                        |
| `src/shiki/bigface-dark.json`          | 派生自 Bigface Dark `palette/bigface.json` 的 `.syntax`（见 `src/shiki/NOTICE.md`）        | MITNC-1.0                                                        |
| `src/components/ui/button.tsx`         | bigface-theme `packages/ui/src/components/ui/button.tsx`                                   | MITNC-1.0                                                        |
| `src/components/bg/button.tsx`         | bigface-theme `packages/ui/src/components/bg/button.tsx`                                   | MITNC-1.0                                                        |
| `src/lib/utils.ts`                     | bigface-theme `packages/ui/src/lib/utils.ts`                                               | MITNC-1.0                                                        |
| `public/fonts/OpenSans-latin.woff2`    | Open Sans（自托管 latin 子集，`src/styles/fonts.css` 引用）                                | SIL Open Font License 1.1（`public/fonts/OpenSans-LICENSE.txt`） |
| `public/fonts/QuBlack*.woff2`          | QuBlack Sans / Mono（自托管）                                                              | SIL Open Font License 1.1（`public/fonts/OFL.txt`）              |

站点自身许可见 `LICENSE`。
