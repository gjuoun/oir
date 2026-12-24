---

title: commands 与 skills
description: 自定义 slash commands、SKILL.md skills、$ARGUMENTS 展开与 /skills 列表。
order: 9
section: capabilities
---

# commands 与 skills

oir 有两种把常用指令变成可复用文本的机制：commands 是可带参数的 Markdown 模板，skills 是含 `SKILL.md` 的目录。

## commands

- **加载**：`<config dir>/commands` 先加载，`<cwd>/.oir/commands` 后加载并覆盖同名命令（`crates/oir/src/kernel/commands/registry.rs`）。
- **命名**：`review.md` 对应 `/review`；子目录 `git/commit.md` 对应 `/git:commit`。命令名限 `[a-z0-9_-]`，目录递归深度上限 4，单文件上限 1 MiB；`compact` 与 `skills` 是保留名，同名文件会报 warning 并跳过。
- **frontmatter**：支持 `description`、`argument-hint` 与 `model`（model pin：该命令在 pin 的模型上运行；`catalog::resolve` 不接受时会 warning 并回退到会话模型）。
- **参数展开**：正文里的 `$ARGUMENTS` 替换为整串参数，`$1`..`$9` 替换为按空白分词的各段（引号分组）；正文没有占位符时自动把参数追加到末尾。`-p` 与 `--prompt-file` 的 prompt 都会走展开，附件（`--file` / `--image`）前缀保留在展开后的正文之前。

## skills

- **发现**：搜索根按顺序为 `~/.agents/skills`、`<config dir>/skills`、`<cwd>/.agents/skills`、`<cwd>/.oir/skills`，最后是 `skills.roots` 追加的目录；同名 skill 后者覆盖前者（`crates/oir/src/kernel/skills/registry.rs`）。
- **格式**：每个 skill 是一个包含 `SKILL.md` 的目录；`SKILL.md` 上限 1 MiB，frontmatter 的 `description` 必填，`name` 缺失时用目录名。无效 skill 记入 issues 并跳过。`skills.shared_roots=false` 关闭两处 `.agents` 根，`skills.exclude` 按名称屏蔽。
- **注入与展开**：系统提示只注入每个 skill 的 name / description / SKILL.md 路径；`/name` 展开时渲染正文与 skill 目录下的文件清单。
- **`/skills`**：`-p "/skills"` 直接打印已安装 skill 列表并退出，不打开 store、不调模型；内置 `/skills` 优先于同名自定义命令。

commands 与 skills 的目录搜索规则同样出现在 [配置](/docs/configuration/)。
