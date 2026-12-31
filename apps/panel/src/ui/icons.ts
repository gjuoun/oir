import checkAsset from "./icons/check.svg";
import chevronDownAsset from "./icons/chevronDown.svg";
import chevronRightAsset from "./icons/chevronRight.svg";
import externalLinkAsset from "./icons/externalLink.svg";
import gitBranchAsset from "./icons/gitBranch.svg";
import plusAsset from "./icons/plus.svg";
import xAsset from "./icons/x.svg";

export const ICON_NAMES = [
	"x",
	"chevronDown",
	"chevronRight",
	"plus",
	"check",
	"externalLink",
	"gitBranch",
] as const;

export type IconName = (typeof ICON_NAMES)[number];

export type IconTint =
	| "foreground"
	| "primary-foreground"
	| "muted-foreground"
	| "primary"
	| "destructive"
	| "success"
	| "warning"
	| "info"
	| "purple";

export const ICON_PATH_DATA: Record<IconName, string> = {
	x: "<path d=\"M18 6 6 18\"/><path d=\"m6 6 12 12\"/>",
	chevronDown: "<path d=\"m6 9 6 6 6-6\"/>",
	chevronRight: "<path d=\"m9 18 6-6-6-6\"/>",
	plus: "<path d=\"M5 12h14\"/><path d=\"M12 5v14\"/>",
	check: "<path d=\"M20 6 9 17l-5-5\"/>",
	externalLink:
		"<path d=\"M15 3h6v6\"/><path d=\"M10 14 21 3\"/><path d=\"M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6\"/>",
	gitBranch:
		"<line x1=\"6\" x2=\"6\" y1=\"3\" y2=\"15\"/><circle cx=\"18\" cy=\"6\" r=\"3\"/><circle cx=\"6\" cy=\"18\" r=\"3\"/><path d=\"M18 9a9 9 0 0 1-9 9\"/>",
};

export const ICON_ASSETS = {
	x: xAsset,
	chevronDown: chevronDownAsset,
	chevronRight: chevronRightAsset,
	plus: plusAsset,
	check: checkAsset,
	externalLink: externalLinkAsset,
	gitBranch: gitBranchAsset,
};

export function iconTintClass(tint: IconTint): string {
	return "tint-" + tint;
}
