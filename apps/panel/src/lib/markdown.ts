export type LinkAction = "open" | "ignore" | "reject" | "ignore-anchor";

export type MarkdownTone = "default" | "onPrimary";

export interface ToneClasses {
	root?: string;
	paragraph?: string;
	code?: string;
	link?: string;
}

const CONTROL_CHARS = /[\u0000-\u001F\u007F]/g;

export function linkActionFor(rawUrl: string, canOpen: boolean): LinkAction {
	const url = rawUrl.replace(CONTROL_CHARS, "").trim();
	const lower = url.toLowerCase();
	if (lower.startsWith("https://")) {
		return canOpen ? "open" : "ignore";
	}
	if (lower.startsWith("javascript:")) {
		return "reject";
	}
	if (url.startsWith("//")) {
		return "reject";
	}
	if (url.startsWith("#")) {
		return "ignore-anchor";
	}
	return "reject";
}

export function toneClasses(tone?: MarkdownTone): ToneClasses | undefined {
	if (tone !== "onPrimary") {
		return undefined;
	}
	return {
		root: "text-primary-foreground",
		paragraph: "text-primary-foreground",
		code: "text-primary-foreground",
		link: "text-primary-foreground",
	};
}
