// Conversation Sheet: right-side modal panel (560px) showing one session's
// chat-style event history + live SSE. Read-only: no composer, no writes.
// Data comes from loadSessionDetail + SessionEventFeed (lib/detail.ts).
import { effect, List, signal, Text, untracked, View } from "nsh";
import { Button, Sheet } from "nsh/base";
import type { DaemonClient } from "../lib/client.ts";
import {
	SessionEventFeed,
	formatCostMicroDisplay,
	formatTokenCount,
	jobTreeRows,
	loadSessionDetail,
} from "../lib/detail.ts";
import type { RenderBlock, SessionDetailData } from "../lib/detail.ts";
import type { SessionJobsResponse, SessionSummary } from "../lib/types.ts";
import {
	blockKey,
	lastPendingTool,
	readableText,
	relativeTime,
	stringifyValue,
	toneForStatus,
	toolSummary,
} from "../lib/board.ts";
import type { Tone } from "../lib/board.ts";
import { Dot } from "../ui/Dot.tsx";

export interface ConversationSheetProps {
	client: DaemonClient;
	sessionId: string;
	daemonLabel?: string;
	onClose: () => void;
	onOpenSession?: (sessionId: string) => void;
}

function BlockView(props: {
	block: RenderBlock;
	expanded: () => Record<string, boolean>;
	onToggle: (key: string) => void;
}) {
	const isOpen = () => !!props.expanded()[blockKey(props.block)];
	const toggle = () => props.onToggle(blockKey(props.block));
	const textRole = () => {
		const b = props.block;
		return b.type === "text" ? b.role : "";
	};
	const textBody = () => {
		const b = props.block;
		return b.type === "text" ? readableText(b.text) : "";
	};
	const toolName = () => {
		const b = props.block;
		return b.type === "tool_call" ? b.name : "";
	};
	const toolArgs = () => {
		const b = props.block;
		return b.type === "tool_call" ? b.args : "";
	};
	const toolResult = () => {
		const b = props.block;
		return b.type === "tool_call" ? b.result : undefined;
	};
	const toolComplete = () => {
		const b = props.block;
		return b.type === "tool_call" ? b.complete : true;
	};
	const customName = () => {
		const b = props.block;
		return b.type === "custom" ? b.name : "";
	};
	const customJson = () => {
		const b = props.block;
		return b.type === "custom" ? stringifyValue(b.value) : "";
	};

	return (
		<View>
			{props.block.type === "text" ? (
				textRole() === "user" ? (
					<View class="flex-row justify-end">
						<View class="max-w-[80%] rounded-md bg-primary px-3 py-2">
							<Text class="text-sm text-primary-foreground">{textBody()}</Text>
						</View>
					</View>
				) : (
					<View class="gap-1 rounded-md bg-surface px-3 py-2">
						<Text class="text-xs text-muted-foreground">{textRole()}</Text>
						<Text class="text-sm text-foreground">{textBody()}</Text>
					</View>
				)
			) : null}
			{props.block.type === "tool_call" ? (
				<View class="gap-1 rounded-md border border-border bg-surface p-2">
					<View class="flex-row items-center gap-2" onPress={toggle}>
						<Text class={toolComplete() ? "text-xs text-success" : "text-xs text-primary"}>
							{toolComplete() ? "✓" : "●"}
						</Text>
						<Text class="text-xs font-medium text-foreground">{toolName()}</Text>
						<Text class="flex-1 text-xs text-muted-foreground">
							{toolSummary(toolArgs())}
						</Text>
						<Text class="text-xs text-muted-foreground">{isOpen() ? "▾" : "▸"}</Text>
					</View>
					<If when={isOpen()}>
						<View class="gap-1 pt-1">
							<Text class="text-xs text-muted-foreground">args</Text>
							<Text class="font-mono text-xs text-foreground">{toolArgs() || "—"}</Text>
							<Text class="text-xs text-muted-foreground">result</Text>
							<Text class="font-mono text-xs text-foreground">
								{toolResult() !== undefined ? String(toolResult() ?? "") : "—"}
							</Text>
						</View>
					</If>
				</View>
			) : null}
			{props.block.type === "custom" ? (
				<View class="gap-1 rounded-md border border-border bg-surface p-2">
					<View class="flex-row items-center gap-2" onPress={toggle}>
						<Text class="flex-1 text-xs text-muted-foreground">
							{`custom · ${customName()}`}
						</Text>
						<Text class="text-xs text-muted-foreground">{isOpen() ? "▾" : "▸"}</Text>
					</View>
					<If when={isOpen()}>
						<Text class="font-mono text-xs text-foreground">{customJson()}</Text>
					</If>
				</View>
			) : null}
			{props.block.type === "run_started" ? (
				<Text class="py-1 text-center text-xs text-muted-foreground">run started</Text>
			) : null}
			{props.block.type === "run_finished" ? (
				<Text class="py-1 text-center text-xs text-muted-foreground">run finished</Text>
			) : null}
		</View>
	);
}

function Conversation(props: ConversationSheetProps) {
	const summary = signal<SessionSummary | null>(null);
	const blocks = signal<RenderBlock[]>([]);
	const jobs = signal<SessionJobsResponse | null>(null);
	const jobsError = signal<string | null>(null);
	const loading = signal(true);
	const error = signal<string | null>(null);
	const liveStatus = signal("connecting…");
	const eventCount = signal(0);
	const jobsOpen = signal(false);
	const expanded = signal<Record<string, boolean>>({});

	effect(() => {
		const sessionId = props.sessionId;
		const client = untracked(() => props.client);
		let cancelled = false;
		let feed: SessionEventFeed | null = null;
		let stream: ReturnType<DaemonClient["stream"]> | null = null;
		loading.set(true);
		error.set(null);
		liveStatus.set("loading history…");
		jobsOpen.set(false);
		expanded.set({});
		void (async () => {
			try {
				const data: SessionDetailData = await loadSessionDetail(client, sessionId);
				if (cancelled) return;
				feed = new SessionEventFeed(data.normalized, data.nextSinceSeq);
				summary.set(data.summary);
				blocks.set(feed.getBlocks());
				eventCount.set(feed.getEvents().length);
				jobs.set(data.jobs);
				jobsError.set(data.jobsError ?? null);
				loading.set(false);
				liveStatus.set("connecting live…");
				if (cancelled) return;
				const f = feed;
				stream = client.stream({
					resume: { sessionId, sinceSeq: f.resumeSeq() },
					onStatus: (status, err) => {
						if (cancelled) return;
						liveStatus.set(err ? `${status} — ${err}` : status);
					},
					onEvent: (e) => {
						if (cancelled) return;
						if (e.sessionId && e.sessionId !== sessionId) return;
						if (f.addLiveFrame(e)) {
							blocks.set(f.getBlocks());
							eventCount.set(f.getEvents().length);
						}
					},
				});
				void stream.start().catch(() => {
					if (!cancelled) liveStatus.set("error");
				});
			} catch (e) {
				if (cancelled) return;
				loading.set(false);
				liveStatus.set("error");
				error.set(e instanceof Error ? e.message : String(e));
			}
		})();
		return () => {
			cancelled = true;
			stream?.stop();
		};
	});

	const currentSummary = () => summary();
	const summaryLine = () => {
		const s = currentSummary();
		if (!s) return "";
		return `${s.model || "—"} · effort ${s.effort || "—"} · ${formatTokenCount(s.tokens_in_total ?? 0)}↑ ${formatTokenCount(s.tokens_out_total ?? 0)}↓ · ${formatCostMicroDisplay(s.cost_micro_total ?? 0)} · ${relativeTime(s.updated_ns)}`;
	};
	const jobRows = () => jobTreeRows(jobs());
	const descendants = () => jobRows().filter((r) => r.depth > 0).length;
	const jobStatus = () => {
		const list = jobs()?.jobs ?? [];
		const bySession = list.find((x) => x.session_id === props.sessionId);
		if (bySession) return bySession.status;
		const rootJob = list.find((x) => x.parent_session === props.sessionId);
		return rootJob?.status ?? "";
	};
	const activity = (): { tone: Tone; text: string } => {
		if (loading()) return { tone: "muted", text: "loading…" };
		if (error()) return { tone: "error", text: "error" };
		const tool = lastPendingTool(blocks());
		if (tool) return { tone: "primary", text: `running · 正在跑 ${tool}` };
		const js = jobStatus();
		if (js) return { tone: toneForStatus(js), text: js === "running" ? "running" : js };
		if (liveStatus() === "connected") return { tone: "primary", text: "live" };
		if (liveStatus() === "error") return { tone: "error", text: "error" };
		return { tone: "muted", text: liveStatus() };
	};
	const toggle = (key: string) => {
		expanded.update((e) => ({ ...e, [key]: !e[key] }));
	};

	return (
		<View class="h-full flex-1 gap-0">
			<View class="flex-row items-center gap-2 border-b border-border px-4 py-3">
				<View class="flex-1 gap-0.5">
					<Text class="text-sm font-semibold text-foreground">
						{currentSummary()?.title || currentSummary()?.id || props.sessionId}
					</Text>
					<Text class="text-xs text-muted-foreground">
						{props.daemonLabel ?? ""}
					</Text>
				</View>
				<View class="flex-row items-center gap-1.5">
					<Dot tone={activity().tone} pulse={activity().tone === "primary"} />
					<Text class="text-xs text-muted-foreground">{activity().text}</Text>
				</View>
				<Button
					class="rounded-md border border-border px-2 py-1 text-xs text-foreground hover:bg-selection"
					onPress={() => props.onClose()}
				>
					Close
				</Button>
			</View>
			<View class="border-b border-border px-4 py-2">
				<Text class="text-xs text-muted-foreground">
					{currentSummary()
						? summaryLine()
						: loading()
							? "loading…"
							: "—"}
				</Text>
				{error() ? (
					<Text class="text-xs text-destructive">{`Failed to load session: ${error()}`}</Text>
				) : null}
			</View>
			<View class="border-b border-border px-4 py-2">
				<View class="flex-row items-center gap-2" onPress={() => jobsOpen.set(!jobsOpen())}>
					<Text class="flex-1 text-xs text-muted-foreground">
						{jobsError()
							? `swarm unavailable · ${jobsError()}`
							: `swarm · ${descendants()} agent(s) · ${eventCount()} event(s)`}
					</Text>
					<Text class="text-xs text-muted-foreground">{jobsOpen() ? "▾" : "▸"}</Text>
				</View>
				<If when={jobsOpen()}>
					<View class="gap-1 pt-2">
						{jobRows().length === 0 ? (
							<Text class="text-xs text-muted-foreground">No job data.</Text>
						) : null}
						{jobRows().map((row) => (
							<View
								class="flex-row items-center gap-2 rounded-md px-2 py-1 hover:bg-selection"
								onPress={() => {
									if (row.sessionId && row.sessionId !== props.sessionId) {
										props.onOpenSession?.(row.sessionId);
									}
								}}
							>
								<Dot tone={toneForStatus(row.status)} />
								<Text class="flex-1 text-xs text-foreground">
									{`${row.title} (${row.sessionId || "—"}) — ${row.status}`}
								</Text>
							</View>
						))}
					</View>
				</If>
			</View>
			<View class="flex-1 min-h-0">
				<List
					each={blocks()}
					keyExtractor={(b) => blockKey(b)}
					estimatedItemSize={64}
					initialScrollAtEnd={true}
					maintainVisibleContentPosition={{ autoscrollToBottomThreshold: 80 }}
					class="flex-1"
					contentClass="gap-2 p-4"
					empty={<Text class="p-4 text-xs text-muted-foreground">No events yet.</Text>}
				>
					{(b) => <BlockView block={b()} expanded={expanded} onToggle={toggle} />}
				</List>
			</View>
		</View>
	);
}

export function ConversationSheet(props: ConversationSheetProps) {
	return (
		<Sheet
			open={true}
			onOpenChange={({ open }) => {
				if (!open) props.onClose();
			}}
			side="right"
			autoFocus={false}
			backdropClass="bg-black/40"
			popupClass="h-full w-[560px] max-w-full border-l border-border bg-background"
			accessibilityLabel="Session conversation"
		>
			<Conversation
				client={props.client}
				sessionId={props.sessionId}
				daemonLabel={props.daemonLabel}
				onClose={props.onClose}
				onOpenSession={props.onOpenSession}
			/>
		</Sheet>
	);
}
