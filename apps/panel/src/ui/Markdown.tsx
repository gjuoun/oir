import { openUrl } from "nsh";
import { TextView } from "nsh/base";
import { CodeBlock } from "./CodeBlock.tsx";
import { linkActionFor, toneClasses } from "../lib/markdown.ts";
import type { MarkdownTone } from "../lib/markdown.ts";

export function Markdown(props: {
	text: string;
	tone?: MarkdownTone;
	streaming?: boolean;
	canOpen?: boolean;
	class?: string;
}) {
	const tone = props.tone ?? "default";
	const classes =
		tone === "onPrimary"
			? { ...toneClasses(tone), codeBlockCode: "text-code" }
			: { codeBlockCode: "text-code" };
	return (
		<TextView
			markdown={props.text}
			options={{ html: false, images: false, streaming: props.streaming ?? false }}
			links="report"
			classes={classes}
			renderCodeBlock={(v) => <CodeBlock text={v.code} lang={v.language} />}
			class={props.class}
			onLinkPress={(event) => {
				if (linkActionFor(event.url, props.canOpen ?? false) === "open") {
					openUrl(event.url).catch(() => undefined);
				}
			}}
		/>
	);
}
