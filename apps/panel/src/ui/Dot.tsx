// Status dot: one small circle colored by a semantic tone token.
import { View } from "nsh";
import type { Tone } from "../lib/board.ts";

const TONE_CLASS: Record<Tone, string> = {
	primary: "bg-primary",
	success: "bg-success",
	warning: "bg-warning",
	error: "bg-destructive",
	muted: "bg-muted-foreground",
	hollow: "border border-primary",
};

export function Dot(props: { tone: Tone; pulse?: boolean }) {
	return (
		<View
			class={`h-2 w-2 shrink-0 rounded-full ${TONE_CLASS[props.tone]}${props.pulse ? " animate-pulse" : ""}`}
		/>
	);
}
