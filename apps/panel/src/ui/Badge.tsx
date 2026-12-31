import { Text, View } from "nsh";
import type { IconName, IconTint } from "./icons.ts";
import { Icon } from "./Icon.tsx";

export type BadgeTone =
	| "default"
	| "primary"
	| "success"
	| "warning"
	| "error"
	| "muted"
	| "purple";

const TONE_CLASS: Record<BadgeTone, string> = {
	default: "border-border bg-surface text-foreground",
	primary: "border-primary bg-primary text-primary-foreground",
	success: "border-border text-success",
	warning: "border-border text-warning",
	error: "border-border text-destructive",
	muted: "border-border text-muted-foreground",
	purple: "border-border text-purple",
};

const TEXT_CLASS: Record<BadgeTone, string> = {
	default: "text-foreground",
	primary: "text-primary-foreground",
	success: "text-success",
	warning: "text-warning",
	error: "text-destructive",
	muted: "text-muted-foreground",
	purple: "text-purple",
};

const ICON_TINT: Record<BadgeTone, IconTint> = {
	default: "foreground",
	primary: "primary-foreground",
	success: "success",
	warning: "warning",
	error: "destructive",
	muted: "muted-foreground",
	purple: "purple",
};

export function badgeToneClass(tone: BadgeTone): string {
	return TONE_CLASS[tone];
}

export function badgeTextClass(tone: BadgeTone): string {
	return TEXT_CLASS[tone];
}

export function badgeIconTint(tone: BadgeTone): IconTint {
	return ICON_TINT[tone];
}

export function badgeClass(tone: BadgeTone, className?: string): string {
	const base =
		"flex-row items-center gap-1 rounded-full border px-1.5 py-0.5 " +
		TONE_CLASS[tone];
	return className ? base + " " + className : base;
}

export function Badge(props: {
	tone?: BadgeTone;
	icon?: IconName;
	class?: string;
	children: string;
}) {
	const tone = props.tone ?? "default";
	return (
		<View class={badgeClass(tone, props.class)}>
			{props.icon ? <Icon name={props.icon} size={12} tint={badgeIconTint(tone)} /> : null}
			<Text class={"text-xs " + badgeTextClass(tone)}>{props.children}</Text>
		</View>
	);
}
