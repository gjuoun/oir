// OIR panel shell: single-line top bar (title + daemon switcher + add
// daemon), the status-bucket board, and the conversation Sheet opened from
// a card. Read-only observation surface.
import { effect, mount, signal, Text, UrlScheme, View } from "nsh";
import { ConnectionStore, originOf } from "./src/lib/client.ts";
import type { ConnectionState, LocationLike } from "./src/lib/client.ts";
import { daemonLabelFor } from "./src/lib/sessions.ts";
import { Board } from "./src/components/Board.tsx";
import { ConversationSheet } from "./src/components/ConversationSheet.tsx";
import { DaemonSwitcher } from "./src/components/DaemonSwitcher.tsx";

interface SelectedSession {
	baseUrl: string;
	rootSessionId: string;
	sessionId: string;
}

/**
 * NSH web runtime has no usable `globalThis.location`/`history`, so
 * build the bootstrap location from `UrlScheme`: `url()` is the page
 * address (fragment included on the web) and `setUrl()` replaces the
 * current history entry, i.e. `history.replaceState`. Returns
 * undefined when there is no absolute http(s) page address.
 */
function pageLocation(): LocationLike | undefined {
	const href = UrlScheme.url();
	if (!href || !/^https?:\/\//i.test(href)) return undefined;
	const origin = originOf(href);
	if (!origin || origin === "null") return undefined;
	return {
		href,
		origin,
		replaceState: (url) => UrlScheme.setUrl(url),
	};
}

const store = new ConnectionStore();
const connections = signal<ConnectionState[]>(store.getSnapshot());
store.subscribe((states) => connections.set(states));
const selected = signal<SelectedSession | null>(null);

function App() {
	effect(() => {
		const loc = pageLocation();
		if (loc) store.bootstrap(loc);
		for (const conn of store.listConnections()) {
			if (conn.token) store.connect(conn.baseUrl);
		}
	});

	const sel = () => selected();
	return (
		<View class="flex-1 bg-background">
			<View class="flex-row items-center gap-3 border-b border-border px-4 py-2">
				<Text class="text-base font-semibold text-foreground">OIR Panel</Text>
				<DaemonSwitcher store={store} connections={() => connections()} />
				<View class="flex-1" />
			</View>
			<Board
				store={store}
				connections={() => connections()}
				onOpenSession={(baseUrl, sessionId) =>
					selected.set({ baseUrl, rootSessionId: sessionId, sessionId })
				}
			/>
			{sel() ? (
				<ConversationSheet
					client={store.clientFor(sel()!.baseUrl)}
					sessionId={sel()!.sessionId}
					rootSessionId={sel()!.rootSessionId}
					daemonLabel={daemonLabelFor(sel()!.baseUrl)}
					onClose={() => selected.set(null)}
					onOpenSession={(sessionId) => {
						const cur = selected();
						if (cur) selected.set({ baseUrl: cur.baseUrl, rootSessionId: cur.rootSessionId, sessionId });
					}}
				/>
			) : null}
		</View>
	);
}

mount(App);
