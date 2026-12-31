import type { JSX } from "nsh";
import { Button as BaseButton } from "nsh/base";
import type { IconName, IconTint } from "./icons.ts";
import { Icon } from "./Icon.tsx";

export type ButtonVariant = "primary" | "outline" | "ghost" | "danger";
export type ButtonSize = "sm" | "md" | "icon";

const VARIANT_CLASS: Record<ButtonVariant, string> = {
	primary: "bg-primary text-primary-foreground",
	outline: "border border-border bg-surface text-foreground",
	ghost: "text-foreground",
	danger: "border border-border text-destructive",
};

const SIZE_CLASS: Record<ButtonSize, string> = {
	sm: "px-2 py-1 text-xs",
	md: "px-3 py-1.5 text-sm",
	icon: "p-1.5",
};

const VARIANT_ICON_TINT: Record<ButtonVariant, IconTint> = {
	primary: "primary-foreground",
	outline: "foreground",
	ghost: "foreground",
	danger: "destructive",
};

export function buttonVariantClass(variant: ButtonVariant): string {
	return VARIANT_CLASS[variant];
}

export function buttonSizeClass(size: ButtonSize): string {
	return SIZE_CLASS[size];
}

export function buttonIconTint(variant: ButtonVariant): IconTint {
	return VARIANT_ICON_TINT[variant];
}

export function buttonClass(
	variant: ButtonVariant,
	size: ButtonSize,
	className?: string,
): string {
	const base =
		"flex-row items-center justify-center gap-1.5 rounded-md hover:bg-selection";
	const combined = base + " " + VARIANT_CLASS[variant] + " " + SIZE_CLASS[size];
	return className ? combined + " " + className : combined;
}

export function Button(props: {
	variant?: ButtonVariant;
	size?: ButtonSize;
	icon?: IconName;
	disabled?: boolean;
	accessibilityLabel?: string;
	hitSlop?: number;
	class?: string;
	onPress?: () => void;
	children?: JSX.Element;
}) {
	const variant = props.variant ?? "outline";
	const size = props.size ?? "md";
	return (
		<BaseButton
			class={buttonClass(variant, size, props.class)}
			disabled={props.disabled}
			accessibilityLabel={props.accessibilityLabel ?? null}
			hitSlop={props.hitSlop}
			onPress={props.onPress}
		>
			{props.icon ? <Icon name={props.icon} tint={buttonIconTint(variant)} /> : null}
			{props.children}
		</BaseButton>
	);
}
