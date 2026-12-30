// Kanban board: one column per status bucket (Running / Queued / Done /
// Failed / Stopped · Unknown). Data: loadAggregatedSessions() over every
// CONNECTED daemon from the ConnectionStore. A debounced ConnectionStore
// onEvent subscription refreshes the rows while SSE frames arrive.
import { effect, Scroll, signal, Text, View } from "nsh";
import type { ConnectionState, ConnectionStore } from "../lib/client.ts";
import {
	BUCKETS,
	countByBucket,
	rowsForBucket,
	relativeTime,
	toneForStatus,
	totalCostMicro,
} from "../lib/board.ts";
import type { BucketDef } from "../lib/board.ts";
import {
	formatCostMicro,
	formatUpdatedNs,
	loadAggregatedSessions,
} from "../lib/sessions.ts";
import type { AggregatedSessions, RootSessionRow } from "../lib/sessions.ts";
import { formatTokenCount } from "../lib/detail.ts";
import { Dot } from "../ui/Dot.tsx";

export interface BoardProps {
	store: ConnectionStore;
	/** Reactive connection states (the App-level signal accessor). */
	connections: () => ConnectionState[];
	onOpenSession: (baseUrl: string, sessionId: string) => void;
}

function SessionCard(props: {
	row: RootSessionRow;
	onOpen: () => void;
}) {
	const session = () => props.row.session;
	return (
		<View
			class="gap-1.5 rounded-md border border-border bg-surface p-3 hover:bg-selection"
			onPress={() => props.onOpen()}
		>
			<View class="flex-row items-center gap-2">
				<Dot tone={toneForStatus(props.row.status)} pulse={props.row.status === "running"} />
				<Text class="flex-1 text-sm font-medium text-foreground">
					{session().title || session().id}
				</Text>
				<Text class="text-xs text-muted-foreground">
					{relativeTime(session().updated_ns)}
				</Text>
			</View>
			<Text class="text-xs text-muted-foreground">
				{`${session().id} · ${props.row.daemonLabel} · ${session().model || "—"}`}
			</Text>
			<View class="flex-row items-center justify-between gap-2">
				<Text class="text-xs text-muted-foreground">
					{`${formatTokenCount(props.row.tokensIn)}↑ ${formatTokenCount(props.row.tokensOut)}↓ · ${formatCostMicro(props.row.costMicro)}`}
				</Text>
				{props.row.descendantCount ? (
					<Text class="text-xs text-purple">{`⑂ ${props.row.descendantCount}`}</Text>
				) : null}
			</View>
			{props.row.jobsError ? (
				<Text class="text-xs text-warning">{`jobs unavailable · ${props.row.jobsError}`}</Text>
			) : null}
		</View>
	);
}

export function Board(props: BoardProps) {
	const aggregated = signal<AggregatedSessions | null>(null);
	const loading = signal(false);
	const refreshTick = signal(0);
	let lastKey = "";

	const load = async () => {
		const connected = props.connections().filter((c) => c.status === "connected");
		const clients = connected.map((c) => props.store.clientFor(c.baseUrl));
		loading.set(true);
		try {
			aggregated.set(await loadAggregatedSessions(clients));
		} finally {
			loading.set(false);
		}
	};

	effect(() => {
		const connected = props.connections().filter((c) => c.status === "connected");
		const tick = refreshTick();
		const key = `${tick}:${connected.map((c) => c.baseUrl).join("\n")}`;
		if (key === lastKey) return;
		lastKey = key;
		void load();
	});

	// Global SSE fan-out -> debounced board refresh (cards stay live).
	effect(() => {
		let timer: ReturnType<typeof setTimeout> | null = null;
		const off = props.store.onEvent(() => {
			if (timer !== null) return;
			timer = setTimeout(() => {
				timer = null;
				refreshTick.set(refreshTick() + 1);
			}, 800);
		});
		return () => {
			off();
			if (timer !== null) clearTimeout(timer);
		};
	});

	const rows = () => aggregated()?.rows ?? [];
	const counts = () => countByBucket(rows());
	const connectedCount = () =>
		props.connections().filter((c) => c.status === "connected").length;

	const renderColumn = (bucket: BucketDef) => (
		<View class="flex-1 gap-2 min-w-0">
			<View class="flex-row items-center gap-2 rounded-md border border-border bg-surface px-3 py-2">
				<Dot tone={bucket.tone} pulse={bucket.id === "running"} />
				<Text class="flex-1 text-xs font-semibold text-foreground">{bucket.label}</Text>
				<Text class="text-xs text-muted-foreground">{rowsForBucket(rows(), bucket.id).length}</Text>
			</View>
			<Each
				of={rowsForBucket(rows(), bucket.id)}
				key={(row) => `${row.daemonBaseUrl}:${row.session.id}`}
			>
				{(row) => (
					<SessionCard
						row={row()}
						onOpen={() => props.onOpenSession(row().daemonBaseUrl, row().session.id)}
					/>
				)}
			</Each>
		</View>
	);

	return (
		<View class="flex-1">
			<View class="flex-row items-center gap-3 border-b border-border px-4 py-2">
				{BUCKETS.map((bucket) => (
					<View class="flex-row items-center gap-1.5">
						<Dot tone={bucket.tone} pulse={bucket.id === "running"} />
						<Text class="text-xs text-muted-foreground">
							{`${counts()[bucket.id]} ${bucket.label.toLowerCase()}`}
						</Text>
					</View>
				))}
				<View class="flex-1" />
				<Text class="text-xs text-muted-foreground">
					{`${rows().length} session(s) · ${formatCostMicro(totalCostMicro(rows()))} total`}
				</Text>
			</View>
			{aggregated()?.truncations.map((t) => (
				<Text class="px-4 pt-2 text-xs text-warning">{t.notice}</Text>
			))}
			{aggregated()?.errors.map((e) => (
				<Text class="px-4 pt-2 text-xs text-destructive">
					{`${e.daemonLabel}${e.rootId ? ` (${e.rootId})` : ""}: ${e.message}`}
				</Text>
			))}
			{connectedCount() === 0 && !loading() ? (
				<Text class="px-4 pt-3 text-sm text-muted-foreground">
					No connected daemon — add one from the top bar.
				</Text>
			) : rows().length === 0 && !loading() ? (
				<Text class="px-4 pt-3 text-sm text-muted-foreground">No root sessions yet.</Text>
			) : null}
			<Scroll class="flex-1">
				<View class="flex-row items-start gap-3 p-4">
					{BUCKETS.map((bucket) => renderColumn(bucket))}
				</View>
			</Scroll>
		</View>
	);
}
