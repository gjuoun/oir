import type { JSX } from "nsh";
import { Text, View } from "nsh";
import { ContextMenu as BaseContextMenu, MenuItem } from "nsh/base";
import type { IconName } from "./icons.ts";
import { Icon } from "./Icon.tsx";

export interface MenuItemData {
	id: string;
	label: string;
	icon?: IconName;
	disabled?: boolean;
}

export function contextMenuPopupClass(className?: string): string {
	return className ?? "bg-popover border border-border rounded-md p-1";
}

export function menuItemClass(disabled?: boolean): string {
	const color = disabled ? "text-muted-foreground" : "text-foreground";
	return "flex-row items-center gap-2 px-2 py-1.5 text-sm " + color;
}

export function ContextMenu(props: {
	trigger: JSX.Element;
	items: MenuItemData[];
	onSelect: (id: string) => void;
	popupClass?: string;
}) {
	return (
		<BaseContextMenu
			trigger={props.trigger}
			popupClass={contextMenuPopupClass(props.popupClass)}
		>
			{props.items.map((item) => (
				<MenuItem
					class="rounded-md hover:bg-selection"
					disabled={item.disabled}
					onSelect={() => props.onSelect(item.id)}
				>
					<View class={menuItemClass(item.disabled)}>
						{item.icon ? <Icon name={item.icon} size={14} /> : null}
						<Text class={item.disabled ? "text-sm text-muted-foreground" : "text-sm text-foreground"}>{item.label}</Text>
					</View>
				</MenuItem>
			))}
		</BaseContextMenu>
	);
}

export const CardMenu = ContextMenu;
