// Top-bar daemon entry: a Popover trigger showing the primary daemon's
// status dot + label, listing every connection (reconnect / disconnect /
// delete + error), and a "+ Daemon" Dialog with URL + token fields.
import { signal, Text, View } from "nsh";
import { Button, Dialog, Popover } from "nsh/base";
import type { ConnectionState, ConnectionStore } from "../lib/client.ts";
import { connectionTone } from "../lib/board.ts";
import { daemonLabelFor } from "../lib/sessions.ts";
import { Dot } from "../ui/Dot.tsx";
import { Field } from "../ui/Field.tsx";

export interface DaemonSwitcherProps {
	store: ConnectionStore;
	connections: () => ConnectionState[];
}

export function DaemonSwitcher(props: DaemonSwitcherProps) {
	const dialogOpen = signal(false);
	const url = signal("");
	const token = signal("");
	const tried = signal(false);

	const primary = () =>
		props.connections().find((c) => c.status === "connected") ??
		props.connections()[0] ??
		null;
	const triggerLabel = () => {
		const p = primary();
		return p ? daemonLabelFor(p.baseUrl) : "No daemon";
	};
	const primaryTone = () => {
		const p = primary();
		return p ? connectionTone(p.status) : "muted";
	};
	const urlError = () =>
		tried() && !url().trim() ? "Enter a daemon URL, e.g. http://127.0.0.1:8787." : null;
	const submit = () => {
		tried.set(true);
		if (urlError()) return;
		const base = props.store.addConnection(url().trim(), token().trim()).baseUrl;
		url.set("");
		token.set("");
		tried.set(false);
		dialogOpen.set(false);
		props.store.connect(base);
	};

	return (
		<>
			<Popover
				popupClass="w-[420px] rounded-md border border-border bg-surface p-3"
				trigger={
					<Button
						class="flex-row items-center gap-2 rounded-md border border-border bg-surface px-3 py-1.5 text-foreground hover:bg-selection"
						accessibilityLabel="Daemon connections"
					>
						<Dot
							tone={primaryTone()}
						/>
						<Text class="text-sm text-foreground">{triggerLabel()}</Text>
						<Text class="text-xs text-muted-foreground">▾</Text>
					</Button>
				}
			>
				<View class="gap-2">
					{props.connections().length === 0 ? (
						<Text class="text-sm text-muted-foreground">
							No daemons yet — use "+ Daemon".
						</Text>
					) : null}
					{props.connections().map((conn) => (
						<View class="gap-1 rounded-md border border-border bg-background p-2">
							<View class="flex-row items-center gap-2">
								<Dot tone={connectionTone(conn.status)} />
								<Text class="flex-1 text-sm text-foreground">
									{daemonLabelFor(conn.baseUrl)}
								</Text>
								<Text class="text-xs text-muted-foreground">{conn.status}</Text>
							</View>
							<Text class="text-xs text-muted-foreground">{conn.baseUrl}</Text>
							{conn.error ? (
								<Text class="text-xs text-destructive">{conn.error}</Text>
							) : null}
							<View class="flex-row gap-2 pt-1">
								<Button
									class="rounded-md border border-border px-2 py-1 text-xs text-foreground hover:bg-selection"
									onPress={() => props.store.connect(conn.baseUrl)}
								>
									Reconnect
								</Button>
								<Button
									class="rounded-md border border-border px-2 py-1 text-xs text-foreground hover:bg-selection"
									onPress={() => props.store.disconnect(conn.baseUrl)}
								>
									Disconnect
								</Button>
								<Button
									class="rounded-md border border-border px-2 py-1 text-xs text-destructive hover:bg-selection"
									onPress={() => props.store.removeConnection(conn.baseUrl)}
								>
									Delete
								</Button>
							</View>
						</View>
					))}
				</View>
			</Popover>
			<Button
				class="rounded-md border border-border bg-surface px-3 py-1.5 text-sm text-foreground hover:bg-selection"
				onPress={() => dialogOpen.set(true)}
			>
				+ Daemon
			</Button>
			<Dialog
				open={dialogOpen()}
				onOpenChange={({ open }) => dialogOpen.set(open)}
				accessibilityLabel="Add daemon"
				animation="fade"
				backdropClass="bg-black/40"
				class="m-auto w-[420px] max-w-full gap-4 rounded-md border border-border bg-surface p-5"
			>
				{/* biome-ignore lint/a11y/useValidAriaRole: nsh Text takes a React Native AccessibilityRole ("header" is valid there); the Biome web ARIA role list does not include it */}
				<Text role="header" class="text-base font-semibold text-foreground">
					Add daemon
				</Text>
				<Field
					label="Daemon URL"
					value={url()}
					onChange={url.set}
					error={urlError()}
					keyboardType="url"
					returnKeyType="next"
				/>
				<Field
					label="Token"
					value={token()}
					onChange={token.set}
					masked={true}
					returnKeyType="done"
					onSubmit={submit}
				/>
				<View class="flex-row justify-end gap-2">
					<Button
						class="rounded-md border border-border px-3 py-1.5 text-sm text-foreground hover:bg-selection"
						onPress={() => dialogOpen.set(false)}
					>
						Cancel
					</Button>
					<Button
						class="rounded-md bg-primary px-3 py-1.5 text-sm text-primary-foreground hover:bg-selection"
						onPress={submit}
					>
						Add & connect
					</Button>
				</View>
			</Dialog>
		</>
	);
}
