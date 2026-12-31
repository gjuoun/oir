import type { JSX } from "nsh";
import { View } from "nsh";

export type SurfaceTone = "surface" | "card" | "background";

const TONE_CLASS: Record<SurfaceTone, string> = {
	surface: "bg-surface",
	card: "bg-card",
	background: "bg-background",
};

export function surfaceToneClass(tone: SurfaceTone): string {
	return TONE_CLASS[tone];
}

export function surfaceClass(tone: SurfaceTone, className?: string): string {
	const base = "rounded-md border border-border p-3 " + TONE_CLASS[tone];
	return className ? base + " " + className : base;
}

export function Surface(props: {
	tone?: SurfaceTone;
	class?: string;
	onPress?: () => void;
	children: JSX.Element;
}) {
	const tone = props.tone ?? "surface";
	return (
		<View class={surfaceClass(tone, props.class)} onPress={props.onPress}>
			{props.children}
		</View>
	);
}
