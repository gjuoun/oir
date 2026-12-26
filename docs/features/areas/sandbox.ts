// docs/features/areas/sandbox.ts — 「sandbox」4 行（原 docs/feature-map.md 表）。
// 四行全部是 gap：M2 决定不做（dropped）OS sandbox，没有真文件可指，只有计划路径。
import { makeDsl } from "@gjuoun/domain-ts";
import type { OirFields } from "../map.ts";
import { STATUSES } from "../status.ts";

const { area, feature } = makeDsl<OirFields>(STATUSES);

const PLANNED = "crate::plane::sandbox（计划；M2 决定不做 dropped）";

export const sandbox = area("sandbox", {
	seatbelt: feature({
		status: "gap",
		does: "sandbox macOS Seatbelt：sandbox-exec 生成 SBPL 写限制与网络限制——M2 决定不做（dropped）：OS sandbox 不做",
		at: PLANNED,
		entry: "crates/oir/src/tools/shell/mod.rs",
		fields: ["oi: src/sandbox.zig"],
		expect: "rg -n 'sandbox-exec|SBPL' crates/oir/src → 零命中",
	}),
	landlock: feature({
		status: "gap",
		does: "sandbox Linux Landlock：按写根与 network 开关设置规则——M2 决定不做（dropped）：OS sandbox 不做",
		at: PLANNED,
		entry: "crates/oir/src/tools/shell/mod.rs",
		fields: ["oi: src/sandbox.zig"],
		expect: "rg -n -i 'landlock' crates/oir/src → 零命中",
	}),
	scope: feature({
		status: "gap",
		does: "sandbox write roots / network：Scope 收窄写根与网络策略——M2 决定不做（dropped）：OS sandbox 不做（Windows 同：无 AppContainer/Job-Object sandbox，no-op）",
		at: PLANNED,
		entry: "crates/oir/src/tools/shell/mod.rs",
		fields: ["oi: src/sandbox.zig", "oi: src/Scope.zig"],
		expect: "rg -n 'write-root|no-net' crates/oir/src → 零命中（flag 未做）",
		see: ["config-write-roots", "flags-write-root", "flags-no-net"],
	}),
	reexec: feature({
		status: "gap",
		does: "sandbox __sandbox 重入：re-exec 辅助进程约束后 exec 真实命令——M2 决定不做（dropped）：OS sandbox 不做",
		at: PLANNED,
		entry: "crates/oir/src/main.rs",
		fields: ["oi: src/sandbox.zig", "oi: src/main.zig"],
		expect: "rg -n '__sandbox' crates/oir/src → 零命中",
	}),
});
