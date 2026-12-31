import { Text, View } from "nsh";

export interface TruncatedLines {
	shown: string;
	hiddenLines: number;
}

export function truncateLines(text: string, maxLines?: number): TruncatedLines {
	if (text === "") {
		return { shown: "", hiddenLines: 0 };
	}
	const lines = text.split("\n");
	if (maxLines === undefined) {
		return { shown: text, hiddenLines: 0 };
	}
	const limit = maxLines < 0 ? 0 : Math.floor(maxLines);
	if (limit >= lines.length) {
		return { shown: text, hiddenLines: 0 };
	}
	return { shown: lines.slice(0, limit).join("\n"), hiddenLines: lines.length - limit };
}

export function CodeBlock(props: { text: string; lang?: string | null; maxLines?: number }) {
	const truncated = truncateLines(props.text, props.maxLines);
	return (
		<View class="bg-background border border-border rounded-md p-2">
			{props.lang ? <Text class="text-xs text-muted-foreground">{props.lang}</Text> : null}
			<Text class="font-mono text-xs text-code">{truncated.shown}</Text>
			{truncated.hiddenLines > 0 ? (
				<Text class="text-xs text-muted-foreground">{"… " + truncated.hiddenLines + " more lines"}</Text>
			) : null}
		</View>
	);
}
