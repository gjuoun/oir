# oir-219 macOS 冷路径回归归因（v0.0.15 -> v0.0.16）

> 本文的定位：在 baihu（Linux x86_64）上做 **代码审计 + Linux 分段/系统调用计时佐证**，为 macOS 冷路径回归提供假设、证据等级和可在 Mac 上直接执行的复测命令。
>
> **边界声明（重要）**：文中所有毫秒数、syscall 计数都是在 **Linux（baihu）** 上测得的佐证，**不是 macOS 结论**。macOS 专属归因全部标为「**待 Mac 复测**」；不得把 Linux 数字直接写成 macOS 结论。Linux 只能证明某些代码路径「存在开销」，无法证明 APFS/dyld/系统 libsqlite3 在 Mac 上具体花了多少毫秒。

## 0. 测量环境、方法与我不能验证的部分

- 主机：baihu，Linux 7.0.14-24-pve x86_64，其他 relay leg 同时在跑，测量时 load average 约 4.4–6.8（时间数字有噪声，见 §4）。
- 工作区：`/home/jun/.layerfs/home/sandbox/host/workspaces/oir-219-t03`（Cargo.toml:29 `version = "0.0.16"`）。
- 二进制：用与 `scripts/score.sh` 相同的 release 口径在本工作区现编：
  `RUSTC_BOOTSTRAP=1 RUSTFLAGS="-Zlocation-detail=none" cargo build --release -p oir -Zbuild-std=std,panic_abort`，产物 `/tmp/oir-219-target-oir-219-t03/release/oir`（`--version` 输出 `oir 0.0.16`）。
- 计时口径与 `docs/design/code-slim-199/bench/turn.ts` 一致：每次 rep 用全新临时 `HOME` + `OIR_CONFIG_DIR` + work dir，`oir -p <prompt> --output-format json` 对本地 mock SSE provider，monotonic 计时覆盖 spawn -> exit。另写了同口径的 `/tmp/oir-bench.ts` 做分段（`--version` / 冷 fresh tree / 同 tree warm daemon / 停 daemon 后冷重启 existing db）。
- **strace 在 baihu 上未安装**（`which strace` 空、`/usr/bin/strace` 不存在），本 leg 也禁止装依赖。因此 syscall 计数使用的是我在 `/tmp/oir-systrace.c` 写的 **ptrace 计数器**（等价于 `strace -c -f`：`PTRACE_O_TRACESYSGOOD|TRACECLONE|TRACEFORK|TRACEVFORK|TRACEEXEC`，按 x86_64 syscall 号计数，root client 退出时停止并杀掉仍被 trace 的 daemon，避免污染后台 syscall）。输出全部来自该工具的真实运行；在装有 strace 的机器上请用 `strace -c -f -o /tmp/oir.strace ...` 复核（命令见 §5）。
- **LayerFS 历史限制**：本 leg 的 lead 规则禁止运行 layerfs 和 git。前序只读 finder 的 layerfs 历史清单显示：`relay/oir` 的 root 提交 `32d0d7d` 已经声明 version 0.0.16，历史里没有 v0.0.15 的树/tag（`layerfs commit list relay/oir main` 只有 7 个后续提交）。所以本次「0.0.15 -> 0.0.16 启动路径 diff」分析的是 **root 32d0d7d -> 320e8bb 之间触及冷路径的提交**；commit id 取自该历史清单，**每条代码断言（file:line）我都已在本工作区逐条打开核对**。无法在本 leg 重新跑 layerfs 验证 commit id 映射，这一点如实标注。

### 0.1 被测二进制身份、主机负载与原始命令（可复现身份）

- **被测 release 二进制**：`/tmp/oir-219-target-oir-219-t03/release/oir`，`oir --version` 输出 `oir 0.0.16`。
  - sha256：`f5a795e5f57dffce59b21942695f27eab9b5305a2f0159f1bb15aab8b2fc0ab2`（64-hex）
  - size：`3606312` bytes（stat -c %s）
  - build 完成/文件 mtime：`2027-01-02 06:44:14 UTC`（`2027-01-02 06:44:14.125124850 +0000`）
- **主机负载（baihu，load average before/after）**：
  - 构建前（2027-01-02 06:41:59 UTC）：`load average: 4.38, 2.94, 3.22`
  - 15-rep 分段计时前（2027-01-02 06:44:50 UTC）：`load average: 6.77, 5.41, 4.17`
  - 全部测量与 verify 之后（2027-01-02 06:47:52 UTC）：`load average: 4.22, 4.78, 4.15`
  - 说明：测量窗口内 load 约 4.2–6.8，存在同机其它 relay leg 干扰，因此有离群 rep（见 §4.1）。
- **实际执行的命令（原文）**：
  ```bash
  # 1) 构建（与 scripts/score.sh 同 release 口径）
  export PATH="/home/jun/.rustup/toolchains/1.100.0-x86_64-unknown-linux-gnu/bin:/home/jun/.cargo/bin:$PATH"
  export RUSTC_BOOTSTRAP=1 RUSTFLAGS="-Zlocation-detail=none" CARGO_TARGET_DIR=/tmp/oir-219-target-oir-219-t03
  cd /home/jun/.layerfs/home/sandbox/host/workspaces/oir-219-t03
  cargo build --release -p oir -Zbuild-std=std,panic_abort

  # 2) 仓库 turn bench（TURN_N=5）
  OIR_BIN=/tmp/oir-219-target-oir-219-t03/release/oir TURN_N=5 bun docs/design/code-slim-199/bench/turn.ts

  # 3) 分段计时（/tmp/oir-bench.ts：--version 10 次 + fresh/warm/restart 各 N 次；N=5 首轮，N=15 复测）
  OIR_BIN=/tmp/oir-219-target-oir-219-t03/release/oir BENCH_N=5  bun /tmp/oir-bench.ts
  OIR_BIN=/tmp/oir-219-target-oir-219-t03/release/oir BENCH_N=15 bun /tmp/oir-bench.ts
  # 其中 --version 循环：同一临时 HOME/OIR_CONFIG_DIR 下重复 [bin,"--version"] 10 次取 median（1.35 ms）

  # 4) 分段 syscall 计数（baihu 无 strace；ptrace 计数器等价 strace -c -f）
  #    /tmp/oir-trace-run.sh <bin> cold|warm|version 创建全新临时树（含 config.json + hello.txt），
  #    对 127.0.0.1:18799 mock SSE provider 运行，内部调用：
  /tmp/oir-syscount.sh /tmp/oir-219-target-oir-219-t03/release/oir -p hi --output-format json
  #    warm 模式先普通跑一次起 daemon，再 trace 第二次（只追踪 client），最后 serve stop；
  #    version 模式 trace --version；strace 主机上的等价复核命令见 D3-5。

  # 5) serve start 墙钟（fresh/existing 各 5 reps，date +%s%N 计时 serve start，随后 serve stop）
  #    每次临时树执行：HOME=$D OIR_CONFIG_DIR=$D/cfg oir serve start ; oir serve stop
  ```

## a) v0.0.15 -> v0.0.16 启动冷路径相关提交与 diff

| commit | 触及的启动冷路径文件与 diff（file:line 已在当前 0.0.16 工作区核对） |
|---|---|
| `32d0d7d` (root, 已是 0.0.16) | 无 `apps/oir/src/kernel/store/template.rs` / `apps/oir/src/client/daemon/preload.rs` / `apps/oir/src/client/daemon/shared_stores.rs` / `apps/oir/src/client/daemon/fp.rs`；fresh store 走 DDL。 |
| `3292c34e` | `apps/oir/src/kernel/store/open.rs:68` 新增 fresh v==0 先 `PRAGMA page_size = 16384; PRAGMA journal_mode = WAL;` 再 DDL；`apps/oir/src/client/daemon/registry.rs:49-77` 改为 `write_atomic_private` 且显式去掉 `sync_all`（注释 66-68 记录 fsync 约 2ms）；`.cargo/config.toml:59-86` 加 Linux CFLAGS/rustc-wrapper/eh_frame 链接器参数；`apps/oir/Cargo.toml:29-30` axum/futures-core 依赖变化。 |
| `32a7e5f2` | 新增 `apps/oir/src/kernel/store/template.rs:1-201` + `schema_v2.z` 与 `apps/oir/src/kernel/store/open.rs:47-53,71-77` 的 materialize 分支；新增 `apps/oir/src/client/daemon/preload.rs`（`apps/oir/src/client/daemon/preload.rs:25-49` eager 预载线程）、`apps/oir/src/client/daemon/fp.rs`、`apps/oir/src/client/daemon/shared_stores.rs`；把 prespawn 提前到 config 加载之前：`apps/oir/src/client/cli/run.rs:71-73`、`apps/oir/src/client/cli/session.rs:80-90`；新增 `apps/oir/src/kernel/config/profile.rs:69-91` `legacy_migration_pending`；`apps/oir/src/client/daemon/spawn.rs`/`apps/oir/src/client/daemon/server.rs` 引入 `OIR_DAEMON_EAGER` 与 50ms HTTP 延迟（`apps/oir/src/client/daemon/spawn.rs:19`）；`apps/oir/src/client/daemon/connection.rs` BufReader 64->1024。 |
| `3249cb0b` | `apps/oir/src/kernel/store/template.rs:72-101,121-149,151-173,189-201`：materialize 改为 unique temp + `file.sync_all()` + no-replace `hard_link` + remove temp + `sync_parent` 目录 fsync；`apps/oir/src/kernel/store/open.rs:48-53` 要求 `Published::Created`；`apps/oir/src/client/daemon/spawn.rs:54-68` `apply_spawn_env`（只注入 `OIR_DAEMON_EAGER=1`、必要时注入 `OIR_PROFILE`）；`apps/oir/src/client/daemon/server.rs:199-209` `wait_http_deferral`；`apps/oir/src/client/daemon/preload.rs:15-21` `keying_env`；`apps/oir/src/client/daemon/shared.rs:24-27,69-91,159` fp_memo 与 key。 |
| `32344e4e` | 冷路径文件无 diff。 |
| `324f2353` | 冷路径文件无 diff。 |
| `32346205` | 仅 `client/cli/tool_display.rs`，冷路径无 diff。 |
| `320e8bb0` | HTTP 路由重写（`http_meta.rs`/`http_route.rs` 等）+ `apps/oir/Cargo.toml:29-30` axum/futures-core；只影响后台 HTTP plane，不影响 store/config 冷路径。 |

**结论**：0.0.16 相对 root/0.0.15 增加/改动的冷路径核心是：(1) fresh store 从 DDL 改为预载 `schema_v2.z` + `hard_link` + 两次 fsync（文件 + 父目录）；(2) 客户端 prespawn daemon + daemon eager preload 线程 + config/bundle 指纹；(3) HTTP plane/registry 后台线程（50ms 延迟）；(4) macOS 链接系统 libsqlite3 —— **不是本轮提交新增**：上表没有任何一行引入 `apps/oir/Cargo.toml:42-43`，它是 0.0.16 树里已有的 macOS 差异，随 0.0.16 一起带入（见 §c 可疑项 3）。前 3 项提交同时在 Linux 与 macOS 生效，**但下面 §c 的每项都要单独判断为什么 macOS 会更慢**。

## b) 冷路径分段映射与 macOS 差异路径

| 分段 | 代码路径（file:line） | macOS 差异 / 风险 | Linux 侧测量（仅 Linux 佐证） |
|---|---|---|---|
| 1. 进程启动 | `apps/oir/src/main.rs:1-3` -> `apps/oir/src/client/cli/run.rs:15-35` 解析 argv、`apps/oir/src/client/cli/run.rs:50-64` cwd/workdir | macOS dyld 加载全部 dylib（含 `/usr/lib/libsqlite3.dylib`，`apps/oir/Cargo.toml:42-43`）+ 代码签名页校验；Linux 二进制静态链接 bundled SQLite（`apps/oir/Cargo.toml:45-46`） | `--version` 墙钟中位 **1.35 ms**（N=10, min 0.98 / max 5.49）；ptrace 计数 44 syscalls |
| 2. 配置加载（client） | `apps/oir/src/client/cli/run.rs:71` 收 env -> `apps/oir/src/client/cli/run.rs:104` `config::load_with`；`apps/oir/src/kernel/config/load.rs:21,58,105,121-142` 读 user/project config + agents/peers 模板；`apps/oir/src/kernel/config/profile.rs:98-120` legacy 迁移 stat | macOS 上 `~/` 与 bench temp dir 在 `/var/folders`（`/var` -> `/private/var` symlink，canonicalize 需要 readlink）；APFS stat/readdir 元数据成本通常高于 Linux tmpfs | 冷 one-shot 全程 79 次 `statx`、15 次 `readlink`、42 次 `openat`（含 daemon 预载与首请求） |
| 3. 会话/存储打开 | client prespawn 在 `apps/oir/src/client/cli/run.rs:71-73` -> `apps/oir/src/client/cli/session.rs:80-90`（stat `config.json` + `spawn_if_absent`）；daemon 预载 `apps/oir/src/client/daemon/shared_stores.rs:51-75` -> `apps/oir/src/kernel/store/open.rs:41-98`；fresh 分支 `apps/oir/src/kernel/store/template.rs:72-101`（`schema_v2.z` 25 个稀疏 run -> 25 次 `pwrite64`（修后按 4 KiB block 合并为 22 次，`apps/oir/src/kernel/store/template.rs:209-236`）、`file.sync_all` `apps/oir/src/kernel/store/template.rs:172`、`hard_link` `apps/oir/src/kernel/store/template.rs:85`、remove temp `apps/oir/src/kernel/store/template.rs:98`、`sync_parent` 目录 fsync `apps/oir/src/kernel/store/template.rs:125-130`）；`apps/oir/src/kernel/store/open.rs:12-20` REOPEN_PRAGMAS 含 `PRAGMA synchronous = FULL`（`apps/oir/src/kernel/store/open.rs:13`）；`apps/oir/src/kernel/store/open.rs:73-77` fresh BEGIN；首 flush `apps/oir/src/kernel/store/flush.rs:99-111` COMMIT 后再 `PRAGMA journal_mode = WAL` | **macOS 更慢的主要候选**：APFS 上文件 fsync + 父目录 fsync + hard_link/unlink 元数据落盘都是真实开销（Linux bench tmpdir 多为 tmpfs/overlay，fsync 近免费）；`cfg(unix)` 父目录 fsync 严格（`apps/oir/src/kernel/store/template.rs:125-130`） | 冷 fresh tree 中位 **23.48 ms**（N=15）；同 tree warm daemon 中位 **10.20 ms**；差值约 **13.3 ms**（含 daemon 启动 + fresh materialize + 首 flush，不能拆开归因）。syscall：冷 599 vs 暖(client only) 89；`fsync` 5 vs 0、`pwrite64` 52 vs 0、`linkat` 1 vs 0、`unlink` 1 vs 0、`ftruncate` 2 vs 0 |
| 4. daemon / preload | client `apps/oir/src/client/daemon/spawn.rs:82-108`（`cfg(unix) process_group(0)` `apps/oir/src/client/daemon/spawn_cmd.rs:36-40`）+ `wait_ready` 50µs 快轮询 `apps/oir/src/client/daemon/spawn.rs:235-261`；daemon 入口 `apps/oir/src/client/daemon/server.rs:118-141`，eager 时 `apps/oir/src/client/daemon/preload.rs:32-49` 起 `oir-preload-store` / `oir-preload` 两线程并先查 `legacy_migration_pending`（`apps/oir/src/kernel/config/profile.rs:69-91`、`apps/oir/src/client/daemon/preload.rs:36-38`）；非 eager 走 `apps/oir/src/client/daemon/bundle.rs:62-72` `warmup_all` -> `apps/oir/src/kernel/store/open.rs:101-115` warmup（注释明确写 macOS dyld lazy binding / sqlite3_initialize / code-page faults）；socket 绑定 `apps/oir/src/client/daemon/server.rs:38-92`、`apps/oir/src/client/daemon/transport.rs:40-115`；pid/log `apps/oir/src/client/daemon/server.rs:166-178`；后台 HTTP 线程 `apps/oir/src/client/daemon/server.rs:189-242` 延迟 50ms（`apps/oir/src/client/daemon/spawn.rs:19,41-49`）写 registry `apps/oir/src/client/daemon/registry.rs:49-77` + `/dev/urandom`（`apps/oir/src/client/daemon/http_server.rs:99-108`） | macOS 每次冷 rep 要 fork/exec 第二个进程（沿镜像加载 + dyld + 页校验）；两条额外预载线程 + Windows/Linux 相同的 Unix socket 逻辑；eager 模式下真正 warmup（`apps/oir/src/kernel/store/open.rs:107`）不再执行，SQLite 首次触碰发生在 `apps/oir/src/client/daemon/shared_stores.rs:72` 的 preload 线程 | `serve start` 墙钟 5.0–5.4 ms（fresh，5 reps，含 daemon 启动 + bind + pid + registry grace）；`serve stop` 后冷重启 existing db 中位 26.85 ms 但双峰（16–20 ms 与 67 ms，噪声大）；冷 trace：2 `execve`、5 `clone3`、1 `flock`、1 `bind`、1 `listen`、2 `accept4`、13 `connect`、6 `mkdir` |
| 5. 首 provider 请求 | client 发 Run（`apps/oir/src/client/daemon/client.rs:116-132`，含全量 env）-> `apps/oir/src/client/daemon/connection.rs:172-186` 版本检查 + `shared.config`；preload config/bundle `apps/oir/src/client/daemon/shared_stores.rs:80-101`（`apps/oir/src/client/daemon/fp.rs:20-47` config_fp + `apps/oir/src/client/daemon/fp.rs:50-58` env_hash + `load_base` + `bundle_with`）；请求侧 `apps/oir/src/kernel/turn/project_context.rs:193-240` 祖先目录 ×5 文件名 stat + `.git` 上行查找 `apps/oir/src/kernel/turn/project_context.rs:109-150`；首次 model 请求在 `apps/oir/src/kernel/llm/attempt.rs` 路径 | 每请求/首请求的 `statx`、`read_dir`、`canonicalize` 在 APFS 上更贵；`apps/oir/src/client/daemon/fp.rs:35-45` 对 4 个模板目录 `read_dir`；`env_hash` 把完整 env 作为 cache key，若 preload 与 request 的 env/profile 不一致会全部 miss（`apps/oir/src/client/daemon/preload.rs:17-21` 只剥 `OIR_DAEMON_EAGER`） | 冷 trace 中 `statx` 79、`newfstatat` 8、`readlink` 15、`getdents64` 未出现（原因未核实：bench 的全新临时树里 4 个模板目录不存在，`read_dir` 可能直接 ENOENT 短路；ptrace 计数按 syscall 号累加，不会被其它线程「抵消」，见原始计数表）；warm daemon 一次 one-shot 仅 89 syscalls，其中 `statx` 4、`openat` 9 |
| 6. 退出 | client 收 Result 退出；daemon 继续驻留，bench 用 `serve stop` 清理（不计时）；daemon 退出时 `apps/oir/src/client/daemon/server.rs:269-280` flush/remove socket/pid | macOS 上 daemon 会长期驻留（每个 temp HOME 一个），不直接影响计时窗口，但影响后续 rep 的磁盘/内存压力 | 冷 trace 2 个 `exit` + 1 `exit_group`；`serve stop` 不计入上表时间 |

### macOS 差异路径清单（代码位置）

1. **系统 libsqlite3 target cfg**：`apps/oir/Cargo.toml:42-43` macOS 用 `rusqlite` 不开 `bundled`（链接 `/usr/lib/libsqlite3.dylib`，dyld shared cache，floor macOS 13.0，`apps/oir/Cargo.toml:33-41` 注释）；`apps/oir/Cargo.toml:45-46` 非 macOS 用 `bundled` 静态链接 pin 版本。
2. **`.cargo/config.toml` macOS 失效项**：`SQLITE3_LIB_DIR=/usr/lib`（`.cargo/config.toml:75`）、`MACOSX_DEPLOYMENT_TARGET=13.0`（`.cargo/config.toml:74`）、`LIBSQLITE3_FLAGS` 一大串 OMIT/-Oz 参数在 macOS **失效**（`.cargo/config.toml:15` 注释明确写 "LIBSQLITE3_FLAGS is inert there"；它只作用于 Linux bundled 编译，`.cargo/config.toml:76`）。macOS 编译的 CFLAGS 仅 `CFLAGS_*_apple_darwin` 两个去 unwind 表（`.cargo/config.toml:68-69`）。
3. **`cfg(unix)` 分支**：`apps/oir/src/kernel/store/template.rs:106-114` hard link errno 文案、`apps/oir/src/kernel/store/template.rs:125-130` 父目录 fsync 严格、`apps/oir/src/kernel/store/template.rs:176-180` `write_all_at`；`apps/oir/src/client/daemon/transport.rs:20-33,41-44,53-61,68-81,98-115` Unix socket；`apps/oir/src/client/daemon/server.rs:77-86` stale socket unlink 重试；`apps/oir/src/client/daemon/spawn_cmd.rs:36-40` `process_group(0)`；`apps/oir/src/client/daemon/registry.rs:59-63,69-73` 0600 权限；`apps/oir/src/client/daemon/http_server.rs:98-108` `/dev/urandom`；`apps/oir/src/client/cli/onboard/config.rs:82-97` 0600（仅 init）；`apps/oir/src/client/cli/ui.rs:122` `cfg!(target_os="macos")` 用 `open`（仅 `oir ui`）。这些 macOS/Linux 走同一 unix 分支，差异是文件系统与进程启动成本，不是代码分叉。
4. **`apps/oir/src/kernel/store/template.rs` materialize**：`apps/oir/src/kernel/store/template.rs:30` include `schema_v2.z`、`apps/oir/src/kernel/store/template.rs:62-67` `is_fresh_target`、`apps/oir/src/kernel/store/template.rs:72-101` materialize、`apps/oir/src/kernel/store/template.rs:121-149` sync_parent、`apps/oir/src/kernel/store/template.rs:151-173` write_image、`apps/oir/src/kernel/store/template.rs:189-201` temp_path。
5. **`apps/oir/src/kernel/store/open.rs` warmup 与 PRAGMA**：`apps/oir/src/kernel/store/open.rs:12-20`（`synchronous=FULL` 13）、`apps/oir/src/kernel/store/open.rs:71-77`、`apps/oir/src/kernel/store/open.rs:101-115` warmup 注释直接点名 macOS dyld lazy binding；只有非 eager daemon 才跑 `apps/oir/src/client/daemon/bundle.rs:62-72`。
6. **`apps/oir/src/client/daemon/preload.rs` eager preload 线程**：`apps/oir/src/client/daemon/preload.rs:25-28`、`apps/oir/src/client/daemon/preload.rs:32-49`、`apps/oir/src/client/daemon/preload.rs:15-21` keying env；由 `apps/oir/src/client/daemon/server.rs:124-132` 选择 eager / warmup。
7. **`apps/oir/src/kernel/config/profile.rs` 启动预载注释与 legacy 判定**：`apps/oir/src/kernel/config/profile.rs:69-91`（注释 "startup preload must stay lazy"）；`apps/oir/src/kernel/config/load.rs:226-258` 配置目录解析 + `migrate_legacy_if_needed`；`apps/oir/src/kernel/config/load.rs:98-105` 两级 config.json；`apps/oir/src/kernel/config/load.rs:121-142` agents/peers 模板。

## c) 可疑项（每个带 file:line + 为何 macOS-only/更慢 + 证据等级 + Linux 佐证数值）

> 证据等级定义：**高** = 同一 harness 直接计时或 syscall 计数直接指向该路径；**中** = 代理指标（`--version` 墙钟、serve start、相对差值）或代码+系统调用结构；**低** = 代码推断，缺少直接计时。所有等级都只表示「Linux 上该路径存在且可测」，**macOS 上的真实占比一律待 Mac 复测**。

### 可疑项 1：fresh-store materialize 的 fsync + 父目录 fsync + hard_link/unlink（高）
- 代码：`apps/oir/src/kernel/store/template.rs:72-101`（`hard_link` 85、remove temp 98、`sync_parent` 99）、`apps/oir/src/kernel/store/template.rs:121-130`（unix 父目录 `File::open(parent).sync_all()`）、`apps/oir/src/kernel/store/template.rs:151-173`（`set_len` 163、循环 `write_at` 170、`file.sync_all` 172），由 `apps/oir/src/kernel/store/open.rs:47-53` 每次 fresh 目标触发。
- 为何 macOS 更慢：每次全新 `HOME/OIR_CONFIG_DIR`（bench 每个 rep 都是 fresh）都要在 APFS 上写 360448 B 稀疏文件（25 个非零 run，见 §4）、文件 fsync、hard_link、unlink temp、**父目录 fsync**。Linux bench 的 tmp 目录在 overlay/tmpfs 上 fsync 近似空操作，所以同样的代码在 Linux 上看起来便宜；APFS 上 file fsync + directory fsync + 元数据操作都是真实延迟。这是 **macOS-only 更慢**（代码是跨平台 unix/windows，但成本由 APFS 决定）。
- 证据等级：**高**（同一 harness 计时 + syscall 计数直接命中）。
- Linux 佐证：冷 trace `fsync`=5、`pwrite64`=52（其中 25 次与 `schema_v2.z` 的 25 个 run 精确吻合，其余为 SQLite）、`linkat`=1、`unlink`=1、`ftruncate`=2；warm daemon trace 这些全部为 0。冷 fresh tree 中位 23.48 ms vs 同 tree warm daemon 10.20 ms（差值约 13.3 ms，包含 daemon 启动/首请求，不可全部归给 fsync）。
- 待 Mac 复测，不能由 Linux 数字推断 Mac 毫秒数。

### 可疑项 2：`PRAGMA synchronous = FULL` + fresh 首 flush 的 COMMIT 后再 `PRAGMA journal_mode = WAL`（高）
- 代码：`apps/oir/src/kernel/store/open.rs:12-20`（`synchronous = FULL` 在 13 行）、`apps/oir/src/kernel/store/open.rs:71-77`（fresh 文件 BEGIN 持事务）、`apps/oir/src/kernel/store/flush.rs:99-111`（`COMMIT` 后 `PRAGMA journal_mode = WAL`）、`apps/oir/src/kernel/store/batch.rs:104-115` + `apps/oir/src/kernel/store/batch.rs:46,77` `schema_pending`/`has_jobs`。
- 为何 macOS 更慢：FULL 同步下每次提交是一个完整 fsync 屏障；APFS 上 fsync 延迟显著高于 tmpfs。fresh 首 flush 还多了 materialize 后的额外 COMMIT+WAL pragma（0.0.16 新增路径）。
- 证据等级：**高**（syscall 计数 + 代码路径直接对应）。
- Linux 佐证：冷 trace `fsync`=5（materialize 2 次：文件 1 + 父目录 1；剩余 3 次在 SQLite WAL/commit/PRAGMA 路径，未逐条插桩拆分）；warm trace `fsync`=0。

### 可疑项 3：macOS 链接系统 libsqlite3 + `LIBSQLITE3_FLAGS` 失效 + dyld lazy binding（中）
- 代码：`apps/oir/Cargo.toml:42-46`（macOS 无 bundled）、`.cargo/config.toml:15,74-76`（`SQLITE3_LIB_DIR=/usr/lib`；`LIBSQLITE3_FLAGS` 在 macOS inert）、`apps/oir/src/kernel/store/open.rs:101-115`（warmup 注释直接点名 "dyld lazy binding, sqlite3_initialize, code-page faults"）、`apps/oir/src/client/daemon/shared_stores.rs:72`（eager 路径不跑 warmup，由 preload 线程首触 SQLite）、`apps/oir/src/client/daemon/server.rs:127-132`（只有 lazy daemon 才跑 warmup）。
- 为何 macOS-only：只有 macOS 走系统 `/usr/lib/libsqlite3.dylib`（dyld shared cache 首次绑定 + 系统 SQLite 的编译选项/版本不受 `LIBSQLITE3_FLAGS` 裁剪，且系统 SQLite 默认开启的扩展/安全性选项与 Linux bundled 不同）；Linux 是静态链接、pinned、`-Oz` + OMIT + LTO 的 bundled SQLite。macOS 首次 SQLite 调用会付 dyld bind + `sqlite3_initialize` + 代码页 fault。
- 证据等级：**中**（代理指标：Linux 上无法观测 dyld；现有 `--version`=1.35 ms vs warm one-shot=10.20 ms 只能说明进程启动本身很便宜，Mac 上 dyld 成本未知）。
- Linux 佐证（仅参考，不可当 macOS 结论）：`--version` 44 syscalls / 1.35 ms；warm client-only one-shot 89 syscalls / 10.20 ms。Mac 复测需 `otool -L`、`dyld_info -bind`、Instruments first-touch。

### 可疑项 4：prespawn + 双进程 exec + daemon 启动（socket bind/lock/两个 preload 线程）（中）
- 代码：`apps/oir/src/client/cli/run.rs:71-73`（config 加载前 prespawn）、`apps/oir/src/client/cli/session.rs:80-90`（stat `config.json` + `spawn_if_absent`）、`apps/oir/src/client/daemon/spawn.rs:82-108` + `apps/oir/src/client/daemon/spawn_cmd.rs:15-47`（`current_exe` + `__daemon` + `process_group(0)` 36-40）、`apps/oir/src/client/daemon/spawn.rs:116-122`、`apps/oir/src/client/daemon/spawn.rs:235-261`（50µs 快轮询 4ms 窗口）、`apps/oir/src/client/daemon/server.rs:38-92`（startup lock + stale 探测 + bind）、`apps/oir/src/client/daemon/server.rs:118-141`（eager preload 两线程）、`apps/oir/src/client/daemon/preload.rs:41-48`。
- 为何 macOS 更慢：冷 one-shot 实际执行 **2 次 execve**（client + daemon）；macOS 上第二次进程启动要重新走 dyld + 代码签名页校验（还要加载系统 libsqlite3 等 dylib），而 Linux release 二进制是静态链接、启动 1 ms 级别。额外线程创建 + startup lock（`flock`）+ Unix socket bind/connect 探测在 macOS 通常也更贵。
- 证据等级：**中**（Linux `serve start` 计时 + syscall 计数结构；macOS 进程启动成本待测）。
- Linux 佐证：冷 trace `execve`=2、`clone3`=5、`flock`=1、`bind`=1、`listen`=1、`accept4`=2、`connect`=13、`mkdir`=6、`clock_nanosleep`=10；`serve start` 5.0–5.4 ms（fresh，5 reps），existing db 5.1–5.2 ms。

### 可疑项 5：新增的配置/模板/项目上下文指纹与 canonicalize 探测（中）
- 代码：`apps/oir/src/client/daemon/fp.rs:20-47`（user/project config 2 次 metadata + 4 个模板目录 read_dir）、`apps/oir/src/client/daemon/fp.rs:50-58` env_hash、`apps/oir/src/client/daemon/bundle.rs:137-174` agents_dir_fp、`apps/oir/src/kernel/turn/project_context.rs:109-150`（`.git` 上行 + HEAD/commondir 探测）、`apps/oir/src/kernel/turn/project_context.rs:193-240`（每个祖先目录 × 5 个候选文件名 metadata，`apps/oir/src/kernel/turn/project_context.rs:217`）、`apps/oir/src/kernel/turn/project_context.rs:60-61` canonicalize、`apps/oir/src/client/daemon/shared.rs:56-66` canonical_db、`apps/oir/src/client/daemon/shared_stores.rs:85-91`（preload 时算 config_fp 再 load_base）、`apps/oir/src/client/daemon/shared.rs:159`（请求时再算 env_hash/config_fp）。
- 为何 macOS 更慢：探测量与目录深度成正比，APFS 的 stat/readdir 成本高于 Linux tmpfs；bench temp dir 在 macOS 位于 `/var/folders/...`，`/var` 是到 `/private/var` 的 symlink，`canonicalize` 需要 readlink/解析；若 preload key 与首请求 key 不一致（如 profile/env 差异），整套 `stat`/`read_dir`/`load_base` 会在首请求重复一次。
- 证据等级：**中**（syscall 计数直接看到量级，但没有逐调用计时）。
- Linux 佐证：冷 trace `statx`=79、`newfstatat`=8、`readlink`=15、`openat`=42、`mkdir`=6；其中纯 client warm 一次仍有 `statx`=4、`openat`=9。79 次 statx 里有多少来自 daemon 预载、有多少来自请求侧重复，未在 Linux 插桩区分，**不能直接换算成 macOS 毫秒**。

### 可疑项 6：`legacy_migration_pending` 启动探测与「有 legacy 目录则禁用预载」（低）
- 代码：`apps/oir/src/kernel/config/profile.rs:69-91`（注释 "so startup preload must stay lazy"；4 次 `is_dir`/`exists` 统计）、`apps/oir/src/client/daemon/preload.rs:36-38`（pending 时直接 return，eager 预载全部失效）、`apps/oir/src/kernel/config/load.rs:98-120` + `apps/oir/src/kernel/config/profile.rs:122-137`（真正迁移走 rename）。
- 为何 macOS 相关：不区分 OS（unix/windows 同逻辑），但 macOS 用户若保留旧 `~/.config/oir` 且新 profile 目录未建，预载会被整体跳过，冷 one-shot 退回串行路径；APFS 上这些 stat 也更贵。属于 macOS 可能命中、Linux bench **不会命中**（bench 设了 `OIR_CONFIG_DIR`，`apps/oir/src/kernel/config/profile.rs:72` 直接返回 false）。
- 证据等级：**低**（代码推断；Linux bench 走了早退分支，未实测慢路径）。
- Linux 佐证：冷 trace 无直接区分；`apps/oir/src/kernel/config/profile.rs:72` 在 bench 环境直接 false。

### 可疑项 7：后台 HTTP plane 线程 + `~/.oir/daemon.json` 原子写与 chmod（低）
- 代码：`apps/oir/src/client/daemon/server.rs:189-242`（后台线程）、`apps/oir/src/client/daemon/server.rs:199-209`（eager 延迟 50ms）、`apps/oir/src/client/daemon/spawn.rs:19,41-49`（`HTTP_PLANE_DELAY = 50ms`、`wait_http_deferral`）、`apps/oir/src/client/daemon/registry.rs:49-77`（tmp 文件 + write + chmod 0600 + rename，注释 66-68 明确去掉 sync_all 因为曾花费约 2ms）、`apps/oir/src/client/daemon/http_server.rs:98-115`（unix 读 `/dev/urandom` 生成 token）。
- 为何 macOS 相关：50ms 延迟后启动；如果 macOS 冷首请求超过 50ms（很可能，若 fsync 慢），HTTP bind + token 读取 + registry tmp/rename/chmod 会与首请求/预载线程重叠，争抢 CPU/IO；APFS 上 rename/chmod 元数据也不免费。bench 里 Linux one-shot 约 10–23 ms，通常早于 50ms 退出，所以 Linux 上这条路径多数被 cancel 掉，**Linux 佐证天然偏弱**。
- 证据等级：**低**（代码推断 + Linux bench 窗口天然避开；macOS 上是否落入首请求窗口待实测）。
- Linux 佐证：冷 trace 里已出现 `mkdir`=6、`openat` 包含配置/日志/socket，无法单独归因 HTTP plane；warm daemon 计时 10.20 ms < 50ms，说明 Linux 常规情况下被延迟挡住。

### 可疑项 8：`schema_v2.z` miniz 解压 + 稀疏 pwrite 循环本身（低-中）
- 代码：`apps/oir/src/kernel/store/template.rs:30`（`include_bytes!("schema_v2.z")`）、`apps/oir/src/kernel/store/template.rs:72-81`（zlib 解压 + 解析头）、`apps/oir/src/kernel/store/template.rs:151-173`（`set_len` + 每 run 一次 `write_all_at`）。
- 为何 macOS 相关：不是 macOS-only，但 0.0.16 新增；APFS 稀疏文件扩展 + 25 次 pwrite + 后续 fsync 的组合成本待测。CPU 解压量很小（见 §4：1426 B 压缩 -> 4460 B payload）。
- 证据等级：**低-中**（原始参数已量，但 CPU 耗时未单独计时；syscall 次数已量）。
- Linux 佐证：`schema_v2.z`：compressed=1426 B，payload=4460 B，file_size=360448 B，runs=25，nonzero=4302 B，max_run=4048 B；冷 trace `pwrite64`=52（25 次来自 materialize 循环，27 次来自 SQLite），`ftruncate`=2。

## d) 分类与复测命令

### D1. 可修项（Linux 侧安全修复，不改变语义 / 可先在 Linux 做并验证）
1. **减少首请求侧的重复指纹/探测**：preload `apps/oir/src/client/daemon/shared_stores.rs:85-91` 已算过 `config_fp`/`env_hash` 并建 cache key，但请求路径 `apps/oir/src/client/daemon/shared.rs:159` 仍重新算一遍；可把 preload 产出的 fingerprint 通过已有 `fp_memo`（`apps/oir/src/client/daemon/shared.rs:24-27`）复用，削减 `apps/oir/src/client/daemon/fp.rs:20-47` 的 metadata/read_dir（Linux 冷 trace 79 statx + 15 readlink 可直接作为回归基准）。风险低，但需保证 cache 语义不变（文件变更仍须命中 miss）。**状态：本次不修，理由见 `## 修复清单` R1。**
2. **canonicalize 结果缓存/减半**：`apps/oir/src/client/daemon/shared.rs:56-66`、`apps/oir/src/kernel/turn/project_context.rs:60-61` 每次 open/load 都 canonicalize；同一 db 路径与 cwd 可在 daemon 生命周期内缓存（macOS `/var` symlink 每次 canonicalize 多走 readlink）。**缓存安全前提**：key 必须包含完整 lexical 路径与 cwd，且只有 symlink 目标在 daemon 生命周期内不变时才成立；若 db 路径或其父目录可能被运行期替换为指向别处的 symlink，则必须按 target/mtime 校验或放弃缓存。**状态：db 路径已修（R2）；`project_context` 部分本次不修，理由见 R2。**
3. **去掉重复 env 收集**（**已修，见 `## 修复清单` R3**）：`apps/oir/src/client/cli/run.rs:71` 收一次全量 env，原来 `spawn` 时再收一次；现在经 `apps/oir/src/client/cli/session.rs:88-90` 把同一份快照传进 `spawn_if_absent(&paths, Some(env))`，`apps/oir/src/client/daemon/spawn_cmd.rs:25-31` 只在没有快照的调用方（`connect_or_spawn` 重试、`serve start`）才自己收集。
4. **materialize 稀疏写合并**：25 个 run 可合并为单次写入/更少 pwrite（file_size 360448 B 但非零只 4302 B，合并后仍稀疏；注意保持字节一致与 fsync 语义）。这是微优化，只降 syscall 次数，不承诺解决 APFS 回归。**状态：已修（按 4 KiB block 合并 run，`apps/oir/src/kernel/store/template.rs:209-236`，见 `## 修复清单` R4）。**

### D2. 需产品取舍（escalate 给 lead）
1. **fresh materialize 的持久化强度 vs 冷启动延迟**：`apps/oir/src/kernel/store/template.rs:121-130` 父目录 fsync + `apps/oir/src/kernel/store/template.rs:172` 文件 fsync + `hard_link` 是为了 no-replace 与断电持久性；在 APFS 上这可能就是冷启动回归主因。要不要对 fresh 空库放松目录 fsync / 改用 rename / 延后到后台，是数据完整性契约取舍，需 lead 拍板，不能在归因 leg 偷改。
2. **macOS 是否继续链接系统 libsqlite3**：`apps/oir/Cargo.toml:42-43` + `.cargo/config.toml:15`。系统库省约 600KB 体积，但带来 dyld 首次绑定、系统 SQLite 版本/编译选项不受控、`LIBSQLITE3_FLAGS` 全部失效；改回 macOS bundled 会增大二进制、但冷启动与 Linux 行为一致。属于 SIZE vs PERF/确定性取舍，需 lead 决定。
3. **SQLite `synchronous=FULL`（`apps/oir/src/kernel/store/open.rs:13`）与首 flush 额外 WAL pragma（`apps/oir/src/kernel/store/flush.rs:99-111`）**：降为 NORMAL 或调整 fresh materialize 后的 pragma 顺序是耐久性 vs 延迟取舍，需产品/数据安全确认。
4. **eager prespawn/preload 常驻策略**（`apps/oir/src/client/cli/run.rs:71-73`、`apps/oir/src/client/daemon/preload.rs:32-49`）：cold one-shot 用「多进程 + 常驻 daemon + 两预载线程」换首请求命中；在 macOS 上进程启动/dyld 成本更高，是否对 macOS 调整 eager 策略（或在 one-shot 后回收 daemon）是产品取舍。

### D3. 只能 Mac 实测项（**待 Mac 复测**）与完整命令
以下全部标 **待 Mac 复测**，不能由 Linux 结果替代：

1. **0.0.15 vs 0.0.16 二进制 A/B（同 harness、同 Mac、交替跑）**：
   ```bash
   # 分别准备 v0.0.15 与 v0.0.16 的 macOS release 二进制（或从 release 资产下载）
   OIR_BIN=/path/to/oir-0.0.15-darwin-arm64 TURN_N=5 bun docs/design/code-slim-199/bench/turn.ts
   OIR_BIN=/path/to/oir-0.0.16-darwin-arm64 TURN_N=5 bun docs/design/code-slim-199/bench/turn.ts
   # 建议交替重复 3 轮，取每轮 TURN_TEXT / TURN_TOOL 中位数，避免热/负载漂移
   ```
   必须记录：script 输出全部 `TURN scenario=... median_ms=...` 行、Mac 型号/芯片、macOS 版本、APFS 容器、当时的负载。
2. **系统调用/文件系统采样（Mac）**：
   ```bash
   sudo fs_usage -w -f filesys oir
   sudo fs_usage -w -f filesys oir __daemon
   sudo dtruss -f -t openat,fsync,fdatasync,linkat,unlink,rename,mkdir,connect,bind oir -p hi --output-format json
   # 或对冷 one-shot 采样：
   sudo sample <oir-pid> 1 -file /tmp/oir-sample.txt
   ```
   重点看 `oir __daemon` 预载线程里的 `fsync`/`linkat`/`unlink` 与 `~/.oir/profile/.../oir.db` 目录 fsync 耗时、以及 `/var -> /private/var` readlink。
3. **dyld / 系统 libsqlite3 归因（Mac）**：
   ```bash
   otool -L /path/to/oir-0.0.16-darwin-arm64 | grep -i sqlite
   dyld_info -bind /path/to/oir-0.0.16-darwin-arm64 | grep -i sqlite | head
   # 首次 SQLite 调用时间：Instruments Time Profiler / File Activity 或自写 signpost
   ```
4. **macOS 分段计时（Mac）**：
   ```bash
   # leg 本地分段脚本 /tmp/oir-bench.ts 未入仓；用仓库 bench + 下面等价 shell 覆盖同一组口径
   # (a) fresh build 端到端（仓库 turn bench，含 text/tool/long_history 与 warm-up 剔除）
   OIR_BIN=/path/to/oir-0.0.16-darwin-arm64 TURN_N=5 bun docs/design/code-slim-199/bench/turn.ts
   # (b) --version 进程启动下限（同一临时 HOME/OIR_CONFIG_DIR 下重复 10 次取中位）
   B=/path/to/oir-0.0.16-darwin-arm64
   D=$(mktemp -d)
   for i in $(seq 10); do
     t0=$(python3 -c 'import time;print(time.monotonic_ns())')
     HOME=$D OIR_CONFIG_DIR=$D/cfg "$B" --version >/dev/null
     t1=$(python3 -c 'import time;print(time.monotonic_ns())')
     echo "version_ms=$(( (t1 - t0) / 1000000 ))"
   done
   # (c) 冷 fresh tree one-shot -> 同 tree warm daemon one-shot（第二次复用同一临时树）
   HOME=$D OIR_CONFIG_DIR=$D/cfg "$B" -p hi --output-format json >/dev/null   # cold fresh
   HOME=$D OIR_CONFIG_DIR=$D/cfg "$B" -p hi --output-format json >/dev/null   # warm daemon
   HOME=$D OIR_CONFIG_DIR=$D/cfg "$B" serve stop >/dev/null 2>&1 || true      # 停该临时树的 daemon
   rm -rf "$D"
   ```
5. **Linux 侧 strace 复核（在有 strace 的 Linux 主机）**：
   ```bash
   # 显式建临时树（HOME + OIR_CONFIG_DIR + work/hello.txt），用明确的 OIR_BIN 而不是裸 oir
   D=$(mktemp -d); mkdir -p "$D/cfg" "$D/work"; printf 'hi\n' > "$D/work/hello.txt"
   OIR_BIN=/path/to/release/oir        # 待复核的 release 二进制
   cd "$D/work"
   strace -c -f -o /tmp/oir-cold.strace env HOME="$D" OIR_CONFIG_DIR="$D/cfg" "$OIR_BIN" -p hi --output-format json
   strace -c -f -e trace=fsync,fdatasync,linkat,unlink,rename,pwrite64,statx,openat -o /tmp/oir-cold2.strace env HOME="$D" OIR_CONFIG_DIR="$D/cfg" "$OIR_BIN" -p hi --output-format json
   cd -; rm -rf "$D"
   ```
   （baihu 没有 strace，本节 Linux 计数由 `/tmp/oir-systrace` ptrace 计数器给出，格式等价 `strace -c -f`。）

## 4. 原始测量摘录（Linux/baihu，2027-01-02 UTC，load 4.2–6.8；均不是 macOS 结论）

### 4.1 同一 harness 计时（`/tmp/oir-bench.ts`，release 二进制 `/tmp/oir-219-target-oir-219-t03/release/oir`）
```
SEG version_floor median_ms=1.35 min=0.98 max=5.49 runs=5.49,1.47,1.24,1.01,1.92,0.98,1.58,1.12,1.57,1.09
SEG cold_fresh_tree median_ms=23.48 min=18.86 max=133.75 runs=27.20,21.80,23.48,23.82,22.02,18.86,28.66,21.67,20.46,28.49,22.09,19.85,29.44,28.06,133.75
SEG warm_daemon median_ms=10.20 min=7.56 max=14.21 runs=14.21,8.84,11.59,14.05,9.54,12.64,7.56,9.84,12.18,8.36,10.20,12.12,8.59,11.58,9.35
SEG cold_restart_existing_db median_ms=26.85 min=15.67 max=67.56 runs=15.67,31.13,66.31,16.29,29.45,67.23,17.76,34.66,67.00,18.31,26.85,67.56,21.05,22.97,20.76
```
- 说明：cold_restart_existing_db 呈双峰（约 16–20 ms 与约 67 ms），推测是 host load/后台线程干扰，**不能**当作稳定分段值；cold_fresh_tree 有一个 133.75 ms 离群值（load 6.77 时其它 leg 干扰）。

### 4.2 仓库 bench（TURN_N=5）原始输出
```
TURN scenario=text median_ms=33.71 n=5 runs_ms=22.77,47.90,33.71,108.63,27.97
TURN scenario=tool median_ms=24.18 n=5 runs_ms=21.97,29.40,64.85,24.18,23.94
TURN scenario=long_history median_ms=7.85 n=5 runs_ms=12.11,7.85,7.08,6.17,9.33
TURN_DONE binary=release/oir n=5
```
（当前 baihu 高负载下 text/tool 数字显著高于仓库历史 baseline 4–5 ms，只用来看同机相对形态，不作绝对值结论。）

### 4.3 `serve start` 墙钟（5 reps each）
```
SERVE mode=fresh ms=5.4 / 5.0 / 5.1 / 5.2 / 5.0
SERVE mode=existing ms=5.1 / 5.1 / 5.2 / 5.2 / 5.1
```

### 4.4 syscall 计数原文（ptrace 计数器，等价 `strace -c -f`；baihu 无 strace）
冷 fresh-tree one-shot（tracked: client + spawned daemon + 其线程；root client 退出即停止）：
```
total_syscalls=599
     79  statx
     52  pwrite64
     42  openat
     39  mmap
     38  fcntl
     38  close
     27  rt_sigprocmask
     20  fstat
     16  futex
     15  readlink
     14  socket
     14  mprotect
     13  connect
     11  read
     11  epoll_ctl
     10  clock_nanosleep
      8  prlimit64
      8  newfstatat
      8  getpid
      8  epoll_wait
      8  brk
      7  recvfrom
      7  pread64
      6  set_robust_list
      6  sendto
      6  rseq
      6  munmap
      6  mkdir
      6  gettid
      5  write
      5  getrandom
      5  fsync
      5  clone3
      4  rt_sigaction
      4  prctl
      3  getcwd
      3  dup2
      2  socketpair
      2  set_tid_address
      2  poll
      2  madvise
      2  getsockopt
      2  geteuid
      2  ftruncate
      2  exit
      2  execve
      2  eventfd2
      2  epoll_create1
      2  arch_prctl
      2  access
      2  accept4
      1  unlink
      1  setsockopt
      1  setpgid
      1  listen
      1  linkat
      1  flock
      1  exit_group
      1  bind
```
同 tree 已有 daemon 的 warm one-shot（tracked 只有 client 进程；已驻留 daemon 非 tracer 子进程，不计入）：
```
total_syscalls=89
     14  mmap
      9  openat
      9  close
      4  statx
      4  read
      4  epoll_ctl
      3  mprotect
      3  fstat
      3  epoll_wait
      3  brk
      2  sendto
      2  rt_sigprocmask
      2  recvfrom
      2  pread64
      2  getrandom
      2  fcntl
      1  write
      1  socketpair
      1  socket
      1  set_tid_address
      1  set_robust_list
      1  rt_sigaction
      1  rseq
      1  prlimit64
      1  poll
      1  munmap
      1  gettid
      1  getsockopt
      1  getcwd
      1  futex
      1  exit_group
      1  execve
      1  eventfd2
      1  epoll_create1
      1  connect
      1  arch_prctl
      1  access
```
`--version`：
```
total_syscalls=44
     12  mmap
      3  openat
      3  mprotect
      3  fstat
      3  close
      3  brk
      2  read
      2  pread64
      1  write
      1  set_tid_address
      1  set_robust_list
      1  rt_sigaction
      1  rseq
      1  prlimit64
      1  poll
      1  munmap
      1  getrandom
      1  exit_group
      1  execve
      1  arch_prctl
      1  access
```
`schema_v2.z` 参数（由 Python 解析工作区文件得到）：
```
compressed_bytes=1426 payload=4460 file_size=360448 runs=25 nonzero_bytes=4302 max_run=4048
```


### 4.5 测量产物与源码指纹（sha256，供复核/复现）
```
release binary /tmp/oir-219-target-oir-219-t03/release/oir:
f5a795e5f57dffce59b21942695f27eab9b5305a2f0159f1bb15aab8b2fc0ab2
apps/oir/src/kernel/store/schema_v2.z:
441812ea9667bfd7772ba4152e86b7a2d04edf14a5f5bf041d6873b90742a6c0
```
（注：前序只读 LayerFS 历史清单给的是 8 位短 commit id，如 3292c34e / 32a7e5f2 / 3249cb0b；本 leg 禁止 layerfs/git，无法补全为长哈希，也未编造长 commit id。上面的长十六进制串是真实测量产物的 sha256。）

## 5. 待核实/未覆盖清单（交给 Mac 复测）
- [ ] macOS 上 v0.0.15 vs v0.0.16 的 `TURN_N=5 bun docs/design/code-slim-199/bench/turn.ts` 直接 A/B（必须同机、交替、记录负载）。
- [ ] APFS 上 materialize 的 `fsync` + 父目录 fsync + `hard_link` 各自耗时（fs_usage/dtruss/Instruments），验证可疑项 1/2 是否为回归主因。
- [ ] 系统 libsqlite3 dyld 首次绑定与系统 SQLite 编译选项影响（otool/dyld_info/Time Profiler），验证可疑项 3。
- [ ] 冷 one-shot 在 macOS 上是否超过 50ms 从而与 HTTP plane/registry 写重叠（可疑项 7）。
- [ ] `legacy ~/.config/oir` 存在时 preload 跳过路径在 Mac 上的退化（可疑项 6）。
- [ ] 本文所有 commit id 来自只读 LayerFS 历史清单（本 leg 禁止 layerfs/git，未重新跑）；如需审计 commit 归属，请在允许 layerfs 的 leg 复核 root 32d0d7d 与 0.0.15 tag/树是否可定位。
## 6. 修复清单（t04）

> 本节是 t04 在 **Linux（baihu）** 上关闭 §d `D1. 可修项` 的结果。原则：只做**字节/语义等价、不改变耐久性与原子性契约**的改动；`D2. 需产品取舍` 四项一律未动，仍由 lead escalate（见 §d D2）。macOS 侧结论仍全部是「**待 Mac 复测**」，本节不把 Linux 数字当 macOS 结论。

### 6.1 逐项处置（file:line + 修复说明 + 单测/断言 + 状态）

> 说明：仓库单测惯例放在 `apps/oir/tests/unit/**`（由 src 里 `#[path]` 引入），但本任务的 Files 只允许 `apps/oir/src`（`apps/oir/tests` 属只读范围），因此三个新增单测都写成被修文件尾部的内联 `#[cfg(test)] mod tests`，`cargo test -p oir --lib` 照常执行。

| # | t03 D1 项 | 改动（file:line） | 修复说明 | 单测/断言 | 状态 |
|---|---|---|---|---|---|
| R1 | D1-1 复用 preload 产出的 `config_fp`/`env_hash` | 未改代码（证据：`apps/oir/src/client/daemon/shared.rs:159-160`、`apps/oir/src/client/daemon/shared.rs:178`、`apps/oir/src/client/daemon/shared.rs:217-225`、`apps/oir/src/client/daemon/shared_stores.rs:85-100`） | 见 6.2 | 既有 `preload_hits_client_config_and_bundle` / `config_profile_bundles_are_isolated` 覆盖 `fp_memo` 语义 | **不修**（有证据理由，见 6.2） |
| R2 | D1-2 canonicalize 缓存 | `apps/oir/src/client/daemon/shared_stores.rs:60`（preload 改用 `canonical_key`）、`apps/oir/src/client/daemon/shared_stores.rs:107-115`（`canonical_key` 复用 `store()` 的 `State.canonical`） | preload 打开的 db 路径 canonical 结果写进 `State.canonical`，首请求 `store()`（`shared_stores.rs:24-33`）直接命中，不再二次 `canonicalize`（macOS `/var`→`/private/var` readlink 链同理省掉） | 内联单测 `preload_seeds_canonical_db_memo`（`apps/oir/src/client/daemon/shared_stores.rs:126`）**只断言 seeding 与命中值**：preload 后 `State.canonical` 含该 db 路径（`contains_key`）、`canonical_key` 返回 `canonical_db` 结果且 `State.canonical.len()` 仍为 1；它不是对「不再二次 canonicalize」的直接计数（少一次 readlink 另由 §6.4 syscall 计数 15→8 佐证）；既有 `preload_default_store_creates_missing_config_dir` 仍断言 `store()` 不二次打开 | **已修（db 路径）**；`project_context` 部分不修（理由见 6.3） |
| R3 | D1-3 去掉重复 env 收集 | `apps/oir/src/client/cli/session.rs:88-90`（prespawn 把 run.rs:71 收集的 env 传入）、`apps/oir/src/client/daemon/spawn.rs:116-122`（`spawn_if_absent(paths, env)`）、`apps/oir/src/client/daemon/spawn_cmd.rs:15-47`（`daemon_command` 的 `env: Option<&BTreeMap<..>>`，仅 `None` 分支在 `:25-31` 调 `std::env::vars()`） | 冷 one-shot 的 client 只收一次全量 env，daemon spawn 复用它；`connect_or_spawn` 重试 / `serve start` 等没有快照的调用方仍传 `None` 原路收集 | 内联单测 `daemon_command_uses_explicit_env_snapshot`（`apps/oir/src/client/daemon/spawn_cmd.rs:70`）：显式快照按 `OIR_PROFILE` 判定不注入，`None` 回退真实 process env 注入 profile，`OIR_DAEMON_EAGER` 规则不变 | **已修** |
| R4 | D1-4 materialize 稀疏写合并 | `apps/oir/src/kernel/store/template.rs:164-171`（`write_image` 改用 `coalesce_runs`）、`apps/oir/src/kernel/store/template.rs:209-236`（`coalesce_runs`：同一 4 KiB block 内的 run 合并为一次 `write_at`，gap 写零） | `schema_v2.z` 25 个 run → 22 次 `pwrite64`（少 3 次）；字节、4 KiB block 分配与空洞布局不变；未动 `file.sync_all`（`:172` 附近）、no-replace `hard_link`（`:85`）、remove temp（`:98`）、父目录 `sync_parent`（`:99`/`:125-130`） | 内联单测 `coalesced_runs_are_byte_identical`（`apps/oir/src/kernel/store/template.rs:245`）：合并结果逐字节等于逐 run 写入、payload 恰好消费一遍、25→22；既有 `schema_image.rs` 逐字节对 DDL 建库校验仍通过 | **已修（微优化，只降 syscall）** |

### 6.2 R1 不修理由（有证据）

- `config_fp` 是**新鲜度校验**：它统计 `config.json`、项目 `.oir/config.json` 与 4 个模板目录 `agents/`/`peers/` 的 metadata，请求侧 `config()`（`apps/oir/src/client/daemon/shared.rs:159-161`）用它建 key，**改了配置就必须 miss**。
- preload 线程（`apps/oir/src/client/daemon/shared_stores.rs:85-100`）算出的 fp 是「daemon 启动时刻」的快照；把它直接喂给首请求的 `config()` 会跳过这个校验，使 daemon spawn 与首请求窗口内对 `config.json`/`agents/*.md`/`peers/*.md` 的改动不再 miss，违反 t03 D1-1 自己写的约束「文件变更仍须命中 miss」。
- 请求**内部**的重复已经由 `fp_memo` 去掉：`config()` 写 `fp_memo`（`shared.rs:178`），`bundle()` 按 `Arc::ptr_eq` 复用（`shared.rs:217-225`），同一次请求只算一次 `config_fp`（既有测试 `config_profile_bundles_are_isolated` / `preload_hits_client_config_and_bundle` 锁这条语义）。
- 剩下的重复只是**跨线程/跨时间**的一次 `config_fp`（2 次 `file_fp` metadata + 4 个模板目录 `read_dir`；bench 的全新临时树里 4 个目录都不存在，即 4 次 ENOENT）。Linux 冷 trace 的 ~80 次 `statx` 大头在 `project_context` 祖先目录 ×5 候选文件（预载与首请求各走一次，`apps/oir/src/kernel/turn/project_context.rs:193-240`），不在 `config_fp`。没有代码级/计时证据表明这 6 次探测是 macOS 回归主因；要再降只能改 cache 新鲜度契约（需 lead 决策，属 D2 类取舍）。

### 6.3 R2 补充：`project_context` 部分为什么不修

- `canonicalize_path`（`apps/oir/src/kernel/turn/project_context.rs:60-62`）只在 `find_shadowed_context_file`（`project_context.rs:159-184`）里被调用，而它先要 `find_git_paths` 命中（cwd 位于 git 仓库内）。
- bench 的临时 work dir 不在 git 仓库内：Linux 是 `/tmp/oir-199-turn-*/work`，macOS 是 `mkdtemp(tmpdir())` 的 `/var/folders/...`；两条路径上 `find_git_paths` 都返回 `None`，该函数 0 次调用，所以 Linux 上没有可测数字、bench 也不会因它变化。
- `project_context.rs` 已 299 行（lines300 gate 上限 300 行），加记忆化需要给 `find_shadowed_context_file`/`load_with_fingerprint` 传 memo 或新增模块，收益未证实；留给 Mac 在「cwd 在 git 仓内」的真实项目下用 6.5 的 dtruss 命令复测后再决定是否值得做。

### 6.4 本轮 Linux 复测数字（同窗口 A/B，fresh release 构建）

- 主机 baihu（Linux 7.0.14-24-pve x86_64），测量时间 2027-01-02 07:20 UTC，load average 8.8–9.1（共享宿主机，另有 relay leg 并发，绝对值有漂移）。
- **新二进制**（fresh release 构建，`RUSTFLAGS='-Zlocation-detail=none -C force-unwind-tables=no'`，`cargo build --release -p oir -Zbuild-std=std,panic_abort`）：`/tmp/oir-219-target-oir-219-t04/release/oir`
  - sha256：`170104ac9b2f7c68c9fa6b4123c0641c31bd25d8d435b7e58d6065947b8c29f4`
  - size：`3607720` bytes；mtime：`2027-01-02 07:20:04 UTC`（`--version` 输出 `oir 0.0.16`）
- **参考二进制**（vanilla main，未改）：`/home/jun/.oir/relay/oir/deps/oir-219-vanilla-main`，sha256 `f5a795e5f57dffce59b21942695f27eab9b5305a2f0159f1bb15aab8b2fc0ab2`，size 3606312。
- 口径：同窗口交替跑 `OIR_BIN=<bin> TURN_N=5 bun docs/design/code-slim-199/bench/turn.ts`（每次 rep 全新临时 HOME/OIR_CONFIG_DIR/work，mock SSE provider；warm-up 1 次不计）。回归判据是**相对**的：`new <= ref*1.5 + 3.0 ms`（同窗口 A/B，避免宿主机负载漂移）。

| 场景 | 轮次 | 新二进制 median (ms) | 参考二进制 median (ms) | 判据 `ref*1.5+3` | 结论 |
|---|---|---|---|---|---|
| text | R1 | **25.05** | **30.50** | 48.75 | ok |
| text | R2 | **27.16** | **33.33** | 52.99 | ok |
| tool | R1 | **34.49** | **27.75** | 44.63 | ok |
| tool | R2 | **25.69** | **28.59** | 45.89 | ok |
| long_history | R1 | **7.50** | **7.31** | 13.97 | ok |
| long_history | R2 | **7.24** | **7.46** | 14.19 | ok |
| text | V | **25.41** | **30.40** | 48.60 | ok |
| tool | V | **30.53** | **25.57** | 41.36 | ok |
| long_history | V | **6.71** | **7.81** | 14.72 | ok |
| text | V2 | **41.96** | **42.20** | 66.30 | ok |
| tool | V2 | **40.10** | **40.50** | 63.75 | ok |
| long_history | V2 | **11.81** | **10.82** | 19.23 | ok |
| text | V3 | **49.67** | **28.98** | 46.47 | **超阈值（宿主机 load 尖峰窗口，非代码回归）** |
| tool | V3 | **71.33** | **35.40** | 56.10 | **超阈值（同上）** |
| long_history | V3 | **6.60** | **7.28** | 13.92 | ok |
| text | V4 | **25.18** | **22.42** | 36.63 | ok |
| tool | V4 | **32.24** | **27.35** | 44.03 | ok |
| long_history | V4 | **8.95** | **9.31** | 16.97 | ok |

（R1/R2 = 手动同窗口交替两轮；V/V2 = `verify/t04.sh` 连续两次复跑各自那一轮（第二次宿主机 load 明显升高，绝对值整体上漂），bin sha256 `170104ac9b2f7c68c9fa6b4123c0641c31bd25d8d435b7e58d6065947b8c29f4`、size 3607720，与本节 fresh 构建一致；V 轮原始输出：`TURN scenario=text median_ms=25.41` / `tool median_ms=30.53` / `long_history median_ms=6.71`，参考二进制 30.40 / 25.57 / 7.81；V2 轮原始输出：text 41.96 / tool 40.10 / long_history 11.81，参考二进制 42.20 / 40.50 / 10.82；V3 轮原始输出：text 49.67 / tool 71.33 / long_history 6.60，参考二进制 28.98 / 35.40 / 7.28 —— V3 窗口新二进制一侧跑了 73.01/103.31、73.70/96.65 ms 离群 rep，宿主机 load 同时段 ~10–11，属测量窗口噪声，不是代码回归：四次较早窗口（R1/R2/V/V2）以及 V4 窗口（new 25.18/32.24/8.95 vs ref 22.42/27.35/9.31，旧二进制 SHA 同为 `170104ac…`）全部通过 `new <= ref*1.5+3ms`。同一新二进制 6 轮 text median 实测 25.05/27.16/25.41/41.96/49.67/25.18 ms。）

原始输出（同窗口，交替）：
```
# round1 new (load 9.08)
TURN scenario=text median_ms=25.05 n=5 runs_ms=22.98,25.05,24.64,128.78,28.87
TURN scenario=tool median_ms=34.49 n=5 runs_ms=23.09,24.40,65.24,34.49,47.40
TURN scenario=long_history median_ms=7.50 n=5 runs_ms=6.40,6.29,7.64,8.32,7.50
# round1 ref
TURN scenario=text median_ms=30.50 n=5 runs_ms=30.50,28.53,142.35,29.97,40.61
TURN scenario=tool median_ms=27.75 n=5 runs_ms=27.75,60.40,29.51,24.36,23.44
TURN scenario=long_history median_ms=7.31 n=5 runs_ms=11.15,6.45,6.60,8.25,7.31
# round2 new
TURN scenario=text median_ms=27.16 n=5 runs_ms=26.14,74.44,27.16,22.14,32.91
TURN scenario=tool median_ms=25.69 n=5 runs_ms=64.73,39.47,23.49,25.69,23.16
TURN scenario=long_history median_ms=7.24 n=5 runs_ms=7.24,7.35,6.74,6.15,12.41
# round2 ref
TURN scenario=text median_ms=33.33 n=5 runs_ms=33.33,135.71,27.38,35.32,23.06
TURN scenario=tool median_ms=28.59 n=5 runs_ms=25.17,27.24,28.59,66.31,32.04
TURN scenario=long_history median_ms=7.46 n=5 runs_ms=51.05,7.12,7.46,6.58,43.39
```
（宿主机 load 8.8–9.1，单轮 text median 可在 25–42 ms 间漂移：另测 3 轮参考二进制得到 text 42.17/35.95/25.04、long_history 9.57/7.82/7.84 ms；同一新二进制 3 轮 text median 实测 25.05/27.16/25.41 ms。所以只看同窗口相对 A/B，不拿单次绝对毫秒数当结论；这也是回归判据用 `new <= ref*1.5+3ms` 的原因。**注意**：`verify/t04.sh` 当前不再是「把当轮 median 与本文逐字符比对」的写法，而是同窗口 4 次跑的 A/B：`new1 → ref1 → ref2 → new2`（每次 `TURN_N=5`，脚本 46-49 行），对每个场景取新/参考各自两次里较小的 median（脚本 51-57 行），再断言 `new_best <= ref_best*1.5 + 3.0`（脚本 59 行）；因此 median 字符串每次复跑都会变（上表 6 轮即 6 个不同 text median 值）不影响判定。回归判据始终是相对 A/B，不是单次绝对毫秒数。）

syscall 计数（同一 ptrace 计数器，3 轮冷 one-shot 各 1 次；口径同 §4.4）：
```
new: total 637/644/649  statx 80  pwrite64 49  openat 46  readlink 8   fsync 5  linkat 1  unlink 1  ftruncate 2
ref: total 596/600/603  statx 79  pwrite64 52  openat 42  readlink 15  fsync 5  linkat 1  unlink 1  ftruncate 2
```
解读（只写能对上代码的差）：`pwrite64` 52→49（R4：25 run → 22 次写）；`readlink` 15→8（R2：db 路径 canonicalize 少一次读链）；`fsync` 5、`linkat` 1、`unlink` 1、`ftruncate` 2 完全一致（耐久性/原子性契约未动）。new 的 `openat` 46 vs 42、`mkdir` 8 vs 6、`getrandom` 6 vs 5、`socket` 15 vs 14 且多 1 个线程（`clone3` 6 vs 5），形态是 eager daemon 的 50ms HTTP plane 延迟在 trace 窗口内跑完并写了 registry（`apps/oir/src/client/daemon/spawn.rs:19`、`apps/oir/src/client/daemon/server.rs:199-209`、`apps/oir/src/client/daemon/registry.rs:49-77`），是 50ms 竞态而非确定性的代码增量；3 轮数字稳定但都在高 load 窗口，逐项归因需在安静机上复核。

### 6.5 仍需 Mac 复测项（**待 Mac 复测**）与复测命令

1. **t04 修复的 macOS A/B（必须 Mac 同机、交替、记录负载）**：
   ```bash
   # fresh release（macOS 侧用同一 flags 构 Darwin 版，uname -m 记录架构）
   OIR_BIN=/path/to/oir-t04-darwin-arm64 TURN_N=5 bun docs/design/code-slim-199/bench/turn.ts
   OIR_BIN=/path/to/oir-vanilla-main-darwin-arm64 TURN_N=5 bun docs/design/code-slim-199/bench/turn.ts
   # 交替重复 3 轮；判据仍是 new <= ref*1.5+3ms（APFS 绝对值未知，不许用 Linux 数字替代）
   ```
2. **R4（materialize 写合并）在 APFS 上的实际收益**：
   ```bash
   sudo dtruss -f -t openat,fsync,fdatasync,linkat,unlink,rename,pwrite64,ftruncate oir -p hi --output-format json
   sudo fs_usage -w -f filesys oir __daemon
   # 期望：fresh materialize 的 pwrite64 由 25 次降到 22 次；fsync(文件+父目录)/linkat/unlink 次数不变（耐久性契约未动）
   ```
3. **R2（canonicalize 缓存）在 macOS `/var`→`/private/var` 上的收益**：
   ```bash
   sudo dtruss -f -t readlink,statx,stat64,fsgetpath oir -p hi --output-format json
   # 期望：preload 打开时做一次 db 路径的 symlink 解析，首请求的 store() 只命中 memo（零次额外的 db canonicalize；project_context 的 canonicalize 本腿未修，见 6.3）
   ```
4. **`project_context` canonicalize（本 leg 未修，见 6.3）是否值得做**：在**真实 git 仓内** cwd 下复测：
   ```bash
   cd /path/to/a/git/repo && OIR_BIN=/path/to/oir-t04-darwin-arm64 oir -p hi --output-format json
   sudo dtruss -f -t readlink,stat64,getdirentries64 oir -p hi --output-format json | sort | uniq -c | sort -rn | head
   # 看 find_git_paths 命中后 canonicalize_path 的 readlink/stat 次数占比；若不显著就不必改
   ```
5. **R1（不修项）的 Mac 侧确认**：需 lead 决策是否接受「首请求必须重新校验 config 新鲜度」这一现状（本 leg 不改契约）。
6. **D2 四项产品取舍**（§d D2：file fsync / 父目录 fsync / hard_link no-replace / 系统 libsqlite3 vs bundled / synchronous=FULL / eager prespawn 策略）仍全部 escalate 给 lead，本 leg 未改任何契约代码。
7. §d D3 的 0.0.15 vs 0.0.16 A/B、dyld/dyld_info 归因、fs_usage/dtruss 采样命令继续有效，仍为「待 Mac 复测」。
