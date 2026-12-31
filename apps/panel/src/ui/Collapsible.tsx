import type { JSX } from "nsh";
import { Text, View } from "nsh";
import { Collapsible as BaseCollapsible } from "nsh/base";
import type { IconName } from "./icons.ts";
import { Badge } from "./Badge.tsx";
import { Icon } from "./Icon.tsx";

export function collapsibleChevron(open: boolean): IconName {
	return open ? "chevronDown" : "chevronRight";
}

export function Collapsible(props: {
	open: boolean;
	onToggle: () => void;
	title: string;
	summary?: string;
	badge?: string;
	children: JSX.Element;
}) {
	return (
		<BaseCollapsible
			open={props.open}
			content={props.children}
			class="gap-1.5"
		>
			<View
				class="flex-row items-center gap-2"
				onPress={props.onToggle}
				role="button"
				accessibilityState={{ expanded: props.open }}
			>
				<Icon name={collapsibleChevron(props.open)} tint="muted-foreground" />
				<Text class="text-xs font-medium text-foreground">{props.title}</Text>
				<Text class="flex-1 text-xs text-muted-foreground">{props.summary ?? ""}</Text>
				{props.badge ? <Badge>{props.badge}</Badge> : null}
			</View>
		</BaseCollapsible>
	);
}
