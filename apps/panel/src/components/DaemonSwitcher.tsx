// Top-bar daemon entry: a Popover trigger showing the primary daemon's
// status dot + label, listing every connection (reconnect / disconnect /
// delete + error), and a "+ Daemon" Dialog with URL + token fields.
import { signal, Text, View } from "nsh";
import { Dialog, Popover } from "nsh/base";
import type { ConnectionState, ConnectionStore } from "../lib/client.ts";
import { connectionTone } from "../lib/board.ts";
import { daemonLabelFor } from "../lib/sessions.ts";
import { Button } from "../ui/Button.tsx";
import { Dot } from "../ui/Dot.tsx";
import { Icon } from "../ui/Icon.tsx";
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
						variant="outline"
						accessibilityLabel="Daemon connections"
					>
						<Dot
							tone={primary() ? connectionTone(primary()!.status) : "muted"}
						/>
						<Text class="text-sm text-foreground">{triggerLabel()}</Text>
						<Icon name="chevronDown" size={14} />
					</Button>
				}
			>
				<View class="gap-2">
					{props.connections().length === 0 ? (
						<Text class="text-sm text-muted-foreground">
							No daemons yet — use "Daemon".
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
									variant="outline"
									size="sm"
									onPress={() => props.store.connect(conn.baseUrl)}
								>
									Reconnect
								</Button>
								<Button
									variant="outline"
									size="sm"
									onPress={() => props.store.disconnect(conn.baseUrl)}
								>
									Disconnect
								</Button>
								<Button
									variant="danger"
									size="sm"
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
				variant="outline"
				icon="plus"
				onPress={() => dialogOpen.set(true)}
			>
				Daemon
			</Button>
			<Dialog
				open={dialogOpen()}
				onOpenChange={({ open }) => dialogOpen.set(open)}
				accessibilityLabel="Add daemon"
				animation="fade"
				backdropClass="bg-black/40"
				class="m-auto w-[420px] max-w-full gap-4 rounded-md border border-border bg-surface p-5"
			>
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
						variant="ghost"
						onPress={() => dialogOpen.set(false)}
					>
						Cancel
					</Button>
					<Button
						variant="primary"
						onPress={submit}
					>
						Add & connect
					</Button>
				</View>
			</Dialog>
		</>
	);
}
