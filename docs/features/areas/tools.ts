// docs/features/areas/tools.ts — 「工具」17 个节点。
// 工具面 read/media_read/write/edit/bash + job_list/job_status/job_kill/codemode；agent_prompt/agent_steer/agent_kill 由 turn 循环分发（见 tools-agent）；
// 其余 gap（不下沉 / M2 决定不做 dropped）。
import { makeDsl } from "@gjuoun/domain-ts";
import type { OirFields } from "../map.ts";

const { area, feature } = makeDsl<OirFields>();

const FILES = "apps/oir/src/tools/files/mod.rs";
const REGISTRY = "apps/oir/src/tools/mod.rs";
const NOT_SUNK = "rg -n \"<name>\" apps/oir/src/tools → 零命中（未下沉）";

export const tools = area("工具", {
	read: feature({
		status: "done",
		does: "工具 read（OIR-110，对齐 agent-engine）：读文本（start_line/end_line 含尾、越界 clamp、倒序自动交换；输出锚行 <path>#L<a>-<b>[ of <total>] + 右对齐行号；单行 2000 字符 ... (line truncated)、响应 50,000 字符 ... [response truncated at line N of M — narrow start_line/end_line]；>50 MiB 报错含 MB、DOCUMENT_EXTS 报 document、NUL 报 binary）/列目录；图片文件（png/jpeg/gif/webp/bmp，sniff 命中）报错 x.png is an image file; use media_read",
		entry: FILES,
		ui: [FILES, "apps/oir/src/tools/files/read_window.rs", REGISTRY, "apps/oir/src/tools/specs.rs"],
		api: 'name: "read"',
		expect: "cargo test -p oir tools::tests::read → 窗口/截断/守卫用例绿；cargo test -p oir tools::tests::read_image → 图片指向 media_read、binary 与 BM 文本用例绿",
	}),
	"media-read": feature({
		status: "done",
		does: "工具 media_read(path, query?)（OIR-108）：数据半（tools/files/media_read.rs）嗅探 magic bytes 并走 pi 管线（bmp→png、EXIF 转正、≤2000×2000 且 base64 <4.5 MiB 原样、否则 PNG/JPEG 候选缩放；超限/守卫报错）得 image block（OIR-130b：去掉 image umbrella，用自研精简 PNG/GIF/BMP/JPEG-baseline 编解码 + 自研 VP8L 无损 WebP 解码 + miniz_oxide，缩放为双线性；渐进/算术 JPEG 与有损 WebP 在限内直立时原样透传，需解码（超限/EXIF 等）时报省略）；turn 循环特判拦截（kernel/turn/media_read.rs）：选模型（config media_read.image 专用，否则会话模型；input 不含 image 报错 string）→ stream_with 一次新模型请求（user = 图片 block + query，缺省 Describe this image.）→ 文本回答作为工具结果（恒 string，不带图）；四家 wire 承载 user 图片 block",
		entry: FILES,
		ui: [FILES, REGISTRY, "apps/oir/src/tools/files/media_read.rs", "apps/oir/src/tools/files/image_codecs/image.rs", "apps/oir/src/tools/files/image_codecs/image_resize.rs", "apps/oir/src/kernel/turn/media_read.rs", "apps/oir/src/kernel/turn/compact.rs", "apps/oir/src/tools/specs.rs"],
		api: 'name: "media_read"',
		expect: "cargo test -p oir tools::tests::media_read → png/jpeg/gif/webp/bmp、缩放/转换/omit/EXIF 与非图片报错用例绿；cargo test -p oir turn::tests::media_read → mock 请求含图片 block + query、文本回答为 tool result、text-only 模型报错、专用模型生效用例绿；cargo test -p oir --test config_bind_e2e read_image → 真二进制 e2e 绿",
	}),
	write: feature({
		status: "done",
		does: "工具 write：创建/覆盖文件并记录改前快照",
		entry: FILES,
		ui: [FILES, "apps/oir/src/tools/specs.rs"],
		api: 'name: "write"',
		expect: "cargo test -p oir tools → write 改前快照用例绿",
	}),
	edit: feature({
		status: "done",
		does: "工具 edit：\u0060edits: [{old_string, new_string}, …]\u0060 数组多块替换（每条唯一命中、区间互不重叠、空 new_string 删除、no-op 报错、全有或全无）",
		entry: FILES,
		ui: [FILES, "apps/oir/src/tools/files/edit.rs", "apps/oir/src/tools/specs.rs"],
		api: 'name: "edit"',
		expect: "cargo test -p oir tools::tests::edit → 多条 edits/唯一命中/重叠/no-op/原子性用例绿",
	}),
	bash: feature({
		status: "partial",
		does: "工具 bash：执行命令（blocking 固定 30 s（已知长命令 cargo test/build/check/clippy、scripts/check.sh、feature-gate 前台只探 5 s）、到点在未设 timeout_ms 时软截断转后台 job（notify=true、owner=ctx.session，返回 job 句柄与 DO NOT POLL，不杀进程组）；可选 per-call timeout_ms（前后台都收，从 spawn 计时）到期同步杀进程组并结算 cancelled/outcome=timeout，前台在 300ms 量级内返回 timeout 文本结果且不再另投第二条 bash-result，未设 timeout_ms 时既有 30 s promote 语义与 OIR-119 不恢复 config bash_timeout_ms 的立场不变；前台行在 spawn 即登记进 shell/kernel registry（notify=true、owner=ctx.session），job_list 可见、可被 stop/kill 级联杀进程组）；长任务也可直接 background: true 立即返回 [job <id> pid <n>] 句柄，notify 默认 true（false 静默：不唤醒不等待）；完成/被杀在 turn 末被等待并注入 <bash-result job-id=\"…\"> 续跑（带退出码与末 50 行 / ≤6,000 字符输出 tail，DO NOT POLL；timeout 走既有标签下的 timeout 分支文案）；job_status 仅用于一次性查看、job_kill 用于终止；write_paths 仍忽略（无 OS sandbox）；前台 sleep <n>（n ≥ 2 s 或参数不可解析）直接报错 foreground sleep is not allowed（不占 30 s blocking 槽，提示结束 turn 等完成）；prompt 前言 Long commands 规则要求预计超过几秒的命令直接 background: true、不要 sleep 等 job；daemon shutdown 同步杀全部活 bash 进程组",
		entry: FILES,
		ui: [FILES, "apps/oir/src/tools/shell/mod.rs", "apps/oir/src/tools/specs.rs"],
		api: 'name: "bash"',
		expect: "cargo test -p oir tools::tests::bash → schema 含 timeout_ms、30 s 软截断返回 job 句柄且未设 timeout_ms 时 promote 用例不变；cargo test -p oir tools::files::bash::tests → 已知长命令 5 s 探针、普通命令 30 s、test seam 优先用例绿；cargo test -p oir tools::tests::bash_timeout → 后台 timeout 结算 Cancelled/Timeout、前台 timeout_ms=300 被杀返回且无第二条 bash-result、进程组无残留用例绿；cargo test -p oir tools::shell → 后台 timeout/前台登记/kill_all_live_bash 同步杀组用例绿；cargo test -p oir kernel::turn::tests::background_notify → notify job 注入 <bash-result> 续跑、notify=false 不等待、poll limit 仅在有运行 notify job 时触发用例绿",
	}),
	process: feature({
		status: "gap",
		does: "工具 process（旧 job_list/job_status/job_kill 单轮快捷工具）——不再注册：已被 job_list/job_status/job_kill 取代，按 Jun 2027-01-01 决定删除（dropped），代码与测试中不再声明或路由",
		entry: "apps/oir/src/tools/shell/process.rs",
		ui: ["apps/oir/src/tools/shell/process.rs", "apps/oir/src/kernel/turn/job_control.rs"],
		expect: "cargo test -p oir tools_specs_in_order → 12 个静态 spec 的精确顺序与 required 键列表断言绿（不再声明旧工具）",
	}),
	"job-tools": feature({
		status: "done",
		does: "工具 job_list/job_status/job_kill（OIR-177）：统一管理本 session 的 bash/agent/peer job（仅见自身，foreign 与缺失同为 unknown job 错误）；job_list 一行一 job（id/kind/state/elapsed/name），job_status 带 outcome/exit_code/name/transcript 后接实时尾读（bash 读 shell capture、agent/peer 读子 session store 事件，tail_lines 默认 50、上限 1000，running 附 do-not-poll 提示），job_kill 按 kind 路由（bash 进程组；agent 先清 steer handle 再取消 token；peer 先清 fallback 队列与 steer 再取消），且先跑 owner 树级联 pre_kill（递归杀名下子 job、丢弃 pending/steer，父恰一条 cancelled 报告）；poll 记账 5-in-10（最近 10 次工具调用内 5 次 job_list/job_status 查询且本 session 有任一 kind 的 live notify job 时触发，外层 codemode 不计入窗口，job_kill 与其他工具不计，turn 开头与注入后重置）；bash 注册表 64 容量淘汰 delivered 或 notify:false 的 finished 优先、再最旧 finished（running 永不淘汰，双注册表同步移除）；subagent 模板 tools 按名册精确放行工具名（只出现清单中显式写出的名字，例如单个 job_status 仅放行 job_status）",
		entry: "apps/oir/src/kernel/turn/job_control.rs",
		ui: ["apps/oir/src/kernel/turn/job_control.rs", "apps/oir/src/tools/shell/process.rs", "apps/oir/src/tools/shell/poll.rs", "apps/oir/src/client/cli/tool_display.rs"],
		api: 'name: "job_list"',
		expect: "cargo test -p oir kernel::turn::tests::job_tools → owner 隔离/status 尾读与截断/agent kill 清 steer 与 finished no-op/peer MaxTokens/poll 拒绝用例绿；cargo test -p oir tools::shell → 64 淘汰优先级、poll 5-in-10 窗口、kill 不计用例绿",
	}),
	grep: feature({
		status: "gap",
		does: "工具 grep（正则搜索文件内容，gitignore 感知）——不下沉：M2-T10 起工具面对齐 vanilla PI 的 4 个（read/write/edit/bash），见 OIR-28",
		entry: "apps/oir/src/tools/specs.rs",
		ui: ["apps/oir/src/tools/specs.rs"],
		expect: NOT_SUNK,
	}),
	glob: feature({
		status: "gap",
		does: "工具 glob（按 glob 找文件，最新优先）——不下沉：M2-T10 起工具面对齐 vanilla PI 的 4 个（read/write/edit/bash），见 OIR-28",
		entry: "apps/oir/src/tools/specs.rs",
		ui: ["apps/oir/src/tools/specs.rs"],
		expect: NOT_SUNK,
	}),
	"bash-output": feature({
		status: "gap",
		does: "工具 bash_output（读取后台 shell 输出）——不下沉：M2 决定不做（dropped），改用 job_status 工具",
		entry: "apps/oir/src/tools/shell/process.rs",
		ui: ["apps/oir/src/tools/shell/process.rs"],
		expect: NOT_SUNK,
	}),
	"bash-kill": feature({
		status: "gap",
		does: "工具 bash_kill（终止后台 shell）——不下沉：M2 决定不做（dropped），改用 job_kill 工具",
		entry: "apps/oir/src/tools/shell/process.rs",
		ui: ["apps/oir/src/tools/shell/process.rs"],
		expect: NOT_SUNK,
	}),
	"web-fetch": feature({
		status: "gap",
		does: "工具 web_fetch（抓取 URL 转 Markdown/文本/图片）——M2 决定不做（dropped）：web 工具不做",
		at: "crate::tools::web（M2 决定不做 dropped）",
		entry: "apps/oir/src/tools/mod.rs",
		expect: "rg -n 'fn web_fetch|mod web' apps/oir/src/tools → 零命中",
	}),
	"web-search": feature({
		status: "gap",
		does: "工具 web_search（网络搜索）——M2 决定不做（dropped）：web 工具不做",
		at: "crate::tools::web（M2 决定不做 dropped）",
		entry: "apps/oir/src/tools/mod.rs",
		expect: "rg -n 'fn web_search|mod web' apps/oir/src/tools → 零命中",
	}),
	agent: feature({
		status: "done",
		does: "工具 agent_prompt/agent_steer/agent_kill：按模板启动子 agent（无内置模板：preset 全部来自 <config>/agents/*.md 与 <cwd>/.oir/agents/*.md 模板文件，body 为子 agent system prompt；没有任何模板时三个工具不声明）（fresh/fork；job 始终后台运行——调用立即返回带 job_id 的 ack、报告以 <agent-result job-id=\"…\" name=\"…\" outcome=\"…\"> context 事件（正文即报告、转义 + tainted，job_id/name/outcome/path/usage 只在 payload）在后续 step 送达，无前台模式、无 background 参数，OIR-94）；子 agent 报告落盘到 <temp_dir>/oir/agent-<8hex>-report.md（OIR-117：context 结果 payload 带 path（父会话消息无 report: 路径行；旧会话 agent_report 渲染仍带该行）、根 agent JSON 带 report_path，text 模式跳过根报告写盘）；可在 codemode 内 await 并发调用（受 subagent_max_parallel 限流），父子会话在 turn loop 内处理；三个平级工具：agent_prompt 不带 job_id 新起（preset 必填=模板文件名去 .md，缺失报错列可用 preset；带 job_id 续跑可省略；可选 name 仅对新 job 生效（[A-Za-z0-9._-]{1,64}，落 session 行、显示在结果消息与 job 列表，续跑沿用已存名字、只认 job_id）；可选 workdir 设新 job 的 session cwd，相对路径相对父 cwd 解析、必须已存在目录，不传继承父 cwd，续跑忽略）、带已结束 job_id 时 continue（同一 job 会话、context 保留），运行中/排队中报错提示用 agent_steer；agent_steer 只给运行中/排队中 job 以 job_id 发指令（idle 报错提示用 agent_prompt）；agent_kill 以 job_id 终止当前 turn 为 cancelled 后可再用 agent_prompt 续跑，idle 时幂等返回；术语统一：session=主 Agent、job=subagent job（background job/ACP job）；当前 turn 是 subagent session（不可嵌套，OIR-175 规则 14）或没有任何模板时三个工具不出现；agent_prompt 描述与 api.get('agent_prompt') 的 JSDoc 列全部 preset（名字+description，来自 agents/*.md 模板），payload description=模板 description、ack 不带 description；可选 timeout_ms（新起/continue 都生效，从 submit/register 计时，到期取消当前 turn 并结算 cancelled/outcome=timeout、父恰一条 timeout 报告）；agent_kill 会级联杀其名下子 job 并丢弃排队 steer 与 stale pending（排队 steer 之后不再跑），父收到一条 cancelled 报告",
		entry: "apps/oir/src/kernel/subagent/mod.rs",
		ui: ["apps/oir/src/kernel/subagent/mod.rs", "apps/oir/src/kernel/turn/subagent.rs"],
		api: "Context::Fork",
		expect: "cargo test -p oir subagent → 模板 prompt/continue/steer/kill/深度拒绝/始终后台 ack 用例绿；cargo test -p oir codemode → codemode 内 agent 用例绿；cargo test -p oir agent_executor → timeout 取消结算 outcome=timeout 与子 session 退出回收 notify=false job 用例绿",
	}),
	peer: feature({
		status: "done",
		does: "工具 peer_prompt/peer_steer/peer_kill：peer job 三工具（仅 type: acp；仅当有效 peer 模板存在时声明）——peer_prompt 不带 job_id 必须给 peer 新开、带 job_id 续同一 session（运行中报错提示 peer_steer），同时传 job_id 和 peer / task 纯空白 / job_id 为空串均报错，model/effort/mode 只在模板；始终后台：立即 ack JSON {job_id, peer, status}，完成在 step 边界注入 <peer-result job-id=\"…\" name=\"…\" outcome=\"…\"> context 事件（正文即本轮 report（assistant 文本汇总，agent_message_chunk 拼接），转义 + tainted、行 tokens 0，job_id/name/outcome/path（transcript）/usage 只在 payload；outcome 取 ok/error/max_tokens/killed/timeout，非 end_turn 的 stopReason 记 error；usage 为 external 记账不进父会话 token/费用合计）；peer_steer 对运行中 job 以同一 session 的第二条 session/prompt 送达（harness 交权时前一条 prompt 以 end_turn 结束、本轮等 steer prompt 响应再结算；harness 忙时拒绝则在当前 prompt 结束后作为同一轮下一条 prompt 重发），送达运行中轮次时 ack 不带 fallback；未在跑（启动中/轮间/取消中）则回退排队并带 fallback:true，非 running job 报错提示 peer_prompt；peer_kill 取消当前 turn 并保留 session（级联递归杀其名下子 job、丢弃 pending，先清已排队的 fallback steer 队列与 steer handle 再取消，排队 steer 不再执行、父收到一条 cancelled 报告；启动阶段被取消的 job 例外：其已排队 steer 以 error 报告丢弃），idle 幂等返回 status:idle；peer_prompt 可选 timeout_ms（新起/continue 都生效，从登记计时，到期取消当前轮并推一条终态 outcome=timeout 报告），缺 job_id 或未知 job_id 返回错误（is_error）；独立槽位 peer_max_parallel（默认 10）满额立即报错不排队；peer_prompt 可选 name 仅对新 job 生效（[A-Za-z0-9._-]{1,64}，落 session 行与 registry、显示在结果消息与 job 列表，续跑沿用已存名字、只认 job_id）；可选 workdir 设新 job cwd（优先级：调用参数 > 父会话 cwd，相对路径相对父 cwd、必须已存在目录，空串报错，续跑忽略，坏路径在占槽位前报错），与 subagent_max_parallel 无关",
		entry: "apps/oir/src/kernel/peer/mod.rs",
		ui: ["apps/oir/src/kernel/turn/peer_host.rs", "apps/oir/src/kernel/peer/job.rs", "apps/oir/src/kernel/peer/job_ops.rs"],
		expect: "cargo test -p oir peer_tools → 声明门控/steer fallback 与 kill 流程/turn 结束等待用例绿；cargo test -p oir peer::tests::job → prompt 校验矩阵（含 job_id+peer、空白 task、空 job_id）/ack/注入/跨会话拒绝/kill-all/槽位上限用例绿",
	}),
	"tool-search": feature({
		status: "gap",
		does: "工具 tool_search（发现延迟加载的 plugin/MCP/web 工具）——M2 决定不做（dropped）：延迟加载工具面不做",
		at: "crate::plane::quickjs（M2 决定不做 dropped）",
		entry: "apps/oir/src/tools/mod.rs",
		expect: "rg -n 'tool_search' apps/oir/src/tools → 零命中",
	}),
	codemode: feature({
		status: "done",
		does: "工具 codemode 是唯一顶层声明（无 config 开关、无 call-time 门）：kernel 恒 codemode-only；每 turn 动态注入 <codemode> 段（每个可达非 MCP 工具一行 name — 短描述（description 第一句），MCP 按 mcp__<server> 收在 MCP Servers 段，工具列表与查工具接口面向的可达工具集均排除 codemode 自身；不再内联 TS 签名、无 16KB 预算，签名由脚本内 api.get(name) 按需取、api.search(prefix|query) 列工具；root 顺序 base→段→append→<project_context>→<cwd>，root 不再渲染 <rules>）；脚本可达内建含 agent_prompt/agent_steer/agent_kill + MCP，MCP 脚本内可调；每次 execute 在宿主侧按当前运行的可达工具规格构建工具规格表（含 tool_line 生成的 JSDoc 签名与 input_schema 参数映射），供 api.get/api.search 同步查询与参数包装直接查阅，不向脚本注入全局工具数组；\u0060// __block.<name>\u0060 … \u0060// __end__\u0060 块抽到 \u0060<tmp>/oir-blocks-<session>/<name>\u0060 并注入 \u0060blocks\u0060 全局；JS 编排（rquickjs；堆上限/超时/cancel；tools.agent_prompt/agent_steer/agent_kill 返回 Promise 可 await，受 subagent_max_parallel 限流，agent_prompt 立即 ack、job 后台运行（报告后续到达）；OIR-108：所有工具调用 resolve 到 string，envelope 只含 content，无 image surface；工具输出按 per-tool policy 封顶（tools/output.rs OutputPolicy：cap=50,000 + head/tail 预览 + 渐进读取提示；FILE/MCP/codemode head 2048/tail 1024，SHELL（bash/job_*）head 1024/tail 2048，write/edit 不设 cap），外层 codemode 结果与 MCP 结果（外层与 codemode 内 tools.mcp__*，dispatch/mcp.rs 走同一 spill_if_needed）超过 50,000 字节都落盘、只回 head/tail 预览；模型投影层留存（OIR-220，kernel/retain.rs）：store 事件保留完整 tool_result 原文，发给模型的投影对 >4,096 字节结果统一输出同尺寸 head/tail 预览 + retained-<tool>-<event-id>.txt 引用（turn funnel 在 store.append 后立即预落盘（turn/tool_calls.rs:198-202），投影期 retain::materialize 为非 funnel 种子/重建补写缺失或不完整文件，写失败不带路径），>50KB 工具层已落盘预览 <=4KB 原样透传不二次落盘；prompt Output 规则提示分页读与过滤 grep）",
		entry: "apps/oir/src/kernel/codemode/mod.rs",
		ui: ["apps/oir/src/kernel/codemode/mod.rs", "apps/oir/src/kernel/codemode/blocks.rs", "apps/oir/src/kernel/codemode/declare.rs", "apps/oir/src/kernel/codemode/declare_types.rs", "apps/oir/src/kernel/codemode/input_shape.rs", "apps/oir/src/kernel/codemode/exec.rs", "apps/oir/src/kernel/turn/tool_calls.rs", "apps/oir/src/kernel/turn/setup.rs", "apps/oir/src/kernel/turn/prompt_sections.rs", "apps/oir/src/kernel/turn/codemode_prompt.rs", "apps/oir/src/kernel/turn/project_context.rs", "apps/oir/src/kernel/turn/compact.rs", "apps/oir/src/kernel/dispatch/mcp.rs", "apps/oir/src/tools/output.rs", "apps/oir/src/kernel/retain.rs", "apps/oir/src/kernel/agent/cache.rs", "apps/oir/src/kernel/context/tokens.rs"],
		api: "rquickjs",
		expect: "cargo test -p oir codemode → 堆上限/超时/cancel/async agent/宿主工具规格表下的 api.get/api.search/input_shape 用例绿；cargo test -p oir codemode_only → 顶层只声明 codemode/<codemode> 段/跨 step 稳定用例绿；cargo test -p oir --test config_bind_e2e codemode → 默认只声明 codemode e2e 绿；cargo test -p oir codemode_results_are_strings_and_image_surface_is_gone → string 结果与 image surface 移除用例绿；cargo test -p oir retain → 投影预览+引用回读/阈值不落盘/>50KB 透传/token 估算用例绿",
	}),
});
