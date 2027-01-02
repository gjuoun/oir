---

title: 配置目录与 Schema
description: 配置目录解析、目录里的文件、项目层配置与 config.json 的 JSON Schema。
order: 9
section: config
---

# 配置目录与 Schema

oir 用配置目录隔离用户配置、事件库与 daemon 状态；配置本身分用户层与项目层。本页说明路径解析、目录内容、项目层与 JSON Schema；各配置键与合并规则见 [配置指南](/zh/docs/configuration/)，命令行 flag 见 [CLI 参考](/zh/docs/cli/)。

## 配置目录解析

按顺序取第一个可用项：

1. `$OIR_CONFIG_DIR`（非空时生效；正常命令中设置为不存在的目录会直接报配置错误并点名 `OIR_CONFIG_DIR`；`oir serve` 不做 `is_dir` 校验，启动时会直接建目录）
2. `$HOME/.oir/profile/<profile>`（`$HOME` 非空时；`<profile>` 的选择见下节）
3. `$XDG_CONFIG_HOME/oir`（仅 `$HOME` 未设置时的回退）

以上都不可用时，不加载用户层配置，事件库退化为相对路径 `oir/oir.db`；daemon 状态目录回退到系统临时目录下的 `oir`。

## Profile 选择

每个 profile 有自己独立的配置根 `$HOME/.oir/profile/<profile>`（配置、事件库与 daemon 状态互不共享）。profile 名就是 preset 名去掉 `oir-` 前缀：`oir-headless` → `headless`、`oir-relay` → `relay`；不写、不带前缀时默认是 `default`。选择顺序为：启动时的 `--profile <PROFILE>` > 环境变量 `$OIR_PROFILE` > `default`。名字必须是单个路径分量（字母、数字、`-`、`_`、`.`，且不能是 `.` 或 `..`），非法名字报配置错误。flag 用法见 [CLI 参考](/zh/docs/cli/)。

- `--profile` 用于 prompt 运行（新建 session / `-p`）以及 `init` / `serve` / `ui` / `peers` / `session list`；`-c` / `--continue` 与 `oir session steer|queue|stop|show` 不带它（同用报冲突并退出 `2`），这些命令改从目标 session 行记录的 profile 定位配置根与 daemon。session 行没有 profile 记录时（或设置了 `OIR_CONFIG_DIR` / 未设置 `HOME`），回退到 `$OIR_PROFILE` / `default`。
- 没有 profile 下载或安装命令：要用哪个 profile，自己建好 `~/.oir/profile/<profile>/` 目录并放入 `config.json` 即可（`oir init` 只写当前生效配置根的模板）。
- 旧位置迁移只发生在 `default` profile 的首次加载：目标根还没有 `config.json` / `oir.db`、旧目录（`$XDG_CONFIG_HOME/oir`，缺省 `$HOME/.config/oir`）存在时，目录内容逐项搬入新根（同名冲突的条目留在旧目录；搬移出错时回退到旧目录）；其他 profile 不迁移。

## 配置目录里的文件

- `config.json`：用户层配置（trusted）。其中可能含 `api_key`，建议设为仅本人可读（`chmod 600`，代码不强制检查）。
- `oir.db`：SQLite 事件库。表结构与迁移见 [工作原理](/zh/docs/architecture/)。
- `daemon.sock` / `daemon.pid` / `daemon.log`：本地 daemon 的 Unix domain socket、进程号与日志（启动时若 `daemon.log` 超过 1 MiB 会先截断清空）。socket 候选路径超过 100 字节时改用 `/tmp/oir-<hash>.sock`（hash 取配置目录 SHA-256 前 6 字节的 12 位十六进制）。Windows 上没有 socket 文件：端点是命名管道 `\\.\pipe\oir-<hash>`（同一 hash），`oir serve status` 的 `socket=` 打印管道名，daemon 退出后管道名随进程释放。macOS、Linux 与 Windows 均不启用 OS 级 sandbox。
- `daemon.lock`：daemon 启动锁（flock，常驻不删）。并发首调时各 daemon 进程在锁内依次做 connect 检查与 bind，只有一个能绑定 socket，其余发现已有 daemon 后直接退出。
- `daemon.json`：本配置目录 daemon 的 HTTP 入口（`addr` / `port` / `token` / `pid`），优雅停止时删除。读取与鉴权见 [HTTP 与 SSE 只读 API](/zh/docs/http-api/)。
- 全局注册表 `~/.oir/daemon.json`（不在配置目录内）：`pid` / `port` / `token` / `socket` / `version` / `started_at`，以 `0600` 原子写入；多 profile 并存时保存最近启动者的条目，daemon 退出只删 pid 与自己一致的条目。`oir serve status|list` 会展示这条注册表记录，发现用法见 [HTTP 与 SSE 只读 API](/zh/docs/http-api/)。
- `agents/*.md`：全局 subagent 模板目录（与项目层 `<cwd>/.oir/agents/*.md` 一并加载，同名时项目模板覆盖全局；没有内置模板，目录里没有文件就没有可用 preset；两个目录都纳入 daemon 的配置缓存指纹，改动模板会自动失效缓存，见 [子 Agent](/zh/docs/subagents/)）。
- `peers/*.md`：全局 peer 模板目录（与项目层 `<cwd>/.oir/peers/*.md` 一并加载，同名时项目模板覆盖全局且项目解析失败 fail-closed；两个目录都纳入 daemon 的配置缓存指纹，与 `agents/*.md` 一样，扩展名大小写不敏感、跟随 symlink、悬空 symlink 也进指纹，见 [Peer 同事](/zh/docs/peers/) 与 [Peer 模板](/zh/docs/peer-templates/)）。
- 全局上下文文件：配置目录下按 `AGENTS.override.md` → `AGENTS.md` → `AGENTS.MD` → `CLAUDE.md` → `CLAUDE.MD` 找第一个可读的普通 UTF-8 文件；它排在 cwd 及其祖先目录的上下文文件之前，一起渲染成 `<project_context>`。
- `transcripts/`：peer 过程输出目录。peer 的对话记录保存为 `peer-<job>-transcript.jsonl`，harness stderr 保存在同目录的 `peer-<job>-stderr.log`（私有 `0600`）；仅在没有配置目录解析时回退到系统临时目录的 `oir/`。见 [工作原理](/zh/docs/architecture/)。
- 配置目录同时是数据目录：超长工具输出落在 `tool-output/<session>/`。

## 项目层配置

每个项目可以在 `<cwd>/.oir/config.json` 放项目层配置（untrusted），在用户层之后加载：

- 普通键覆盖用户层；`providers`、`models` 与 `media_read` 按键逐项合并（同名覆盖、其他保留）；`mcp` 跨层累加（用户层在前、项目层在后）。
- 已删除的键一律报配置错误并点名文件与键；未知顶层键忽略。
- 项目层不能设置 `append_system_prompt` 或 `append_system_prompt_file`；设置任一个都会报配置错误，指出只允许用户配置层。
- 项目层也可以在 `<cwd>/.oir/agents/*.md` 放项目级 subagent 模板（见 [子 Agent](/zh/docs/subagents/)），以及 `<cwd>/.oir/peers/*.md` 放项目级 peer 模板（`type: acp` 只在用户层 `peers/` 允许（项目层 peer 模板一律拒绝）；两个 `peers/` 目录同样纳入 daemon 配置缓存指纹，见 [Peer 模板](/zh/docs/peer-templates/)）。
- 合并所有层后才检查每个模型的 `provider` 是否已定义，因此项目层可以引用用户层的 provider，反之亦然。

## JSON Schema

`config.json` 的 JSON Schema 托管在 <https://oir.qqntt.com/schema/config.schema.json>，按 draft 2020-12 编写。在 `config.json` 顶层写 `"$schema"` 后，编辑器会按它提供补全与校验：

```json
{
  "$schema": "https://oir.qqntt.com/schema/config.schema.json",
  "model": "gpt-5"
}
```

- `$schema` 键本身被 oir 忽略，不影响运行行为。
- schema 校验 JSON 结构、类型、枚举与必填项，拒绝所有已删除的键，并检查 provider 凭据二选一、`media_read` 只接受 `image`，以及 `append_system_prompt` 与 `append_system_prompt_file` 不能同时出现；顶层与多数对象允许未知键，`thinkingLevelMap`、`media_read` 等封闭映射会拒绝未知键。
- schema 不校验跨字段或运行时语义：`model` 是否在 `models` 中、模型的 `provider` 是否已定义、`api_key_env` 与配置值 `${…}` 插值引用的环境变量是否存在、`append_system_prompt_file` 指向的文件是否可读、`media_read.image` 是否指向已配置模型，这些仍在配置加载或会话启动/请求时检查并报错。

配置位置之外，配置键与追加 system prompt 见 [配置指南](/zh/docs/configuration/)，上下文文件加载与 root 系统提示词顺序见 [codemode 沙箱](/zh/docs/codemode/)。
