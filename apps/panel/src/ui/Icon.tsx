import { Image } from "nsh";
import type { IconName, IconTint } from "./icons.ts";
import { ICON_ASSETS, iconTintClass } from "./icons.ts";

export type { IconName, IconTint } from "./icons.ts";

export function Icon(props: {
	name: IconName;
	size?: number;
	class?: string;
	tint?: IconTint;
	accessibilityLabel?: string;
}) {
	const size = props.size ?? 16;
	const tintClass = iconTintClass(props.tint ?? "foreground");
	const className = props.class ? tintClass + " " + props.class : tintClass;
	return (
		<Image
			src={ICON_ASSETS[props.name]}
			style={{ width: size, height: size }}
			class={className}
			accessibilityLabel={props.accessibilityLabel}
		/>
	);
}
