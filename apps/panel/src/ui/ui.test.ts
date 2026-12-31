import { expect, test } from "nsh/test";
import {
	badgeClass,
	badgeIconTint,
	badgeTextClass,
	badgeToneClass,
} from "./Badge.tsx";
import type { BadgeTone } from "./Badge.tsx";
import {
	buttonClass,
	buttonIconTint,
	buttonSizeClass,
	buttonVariantClass,
} from "./Button.tsx";
import type { ButtonSize, ButtonVariant } from "./Button.tsx";
import { collapsibleChevron } from "./Collapsible.tsx";
import { contextMenuPopupClass, menuItemClass } from "./ContextMenu.tsx";
import { ICON_ASSETS, ICON_NAMES, ICON_PATH_DATA, iconTintClass } from "./icons.ts";
import type { IconTint } from "./icons.ts";
import { surfaceClass, surfaceToneClass } from "./Surface.tsx";
import type { SurfaceTone } from "./Surface.tsx";

const HEX_PATTERN = /#[0-9a-fA-F]{3,8}/;

const WHITELIST = new Set(
	(
		"flex-row items-center justify-center gap-1 gap-1.5 gap-2 " +
		"px-1.5 px-2 px-3 py-0.5 py-1 py-1.5 p-1 p-1.5 p-3 " +
		"rounded-md rounded-full border text-xs text-sm font-medium " +
		"bg-primary bg-surface bg-card bg-background bg-popover " +
		"text-foreground text-primary-foreground text-muted-foreground " +
		"text-destructive text-success text-warning text-purple " +
		"border-border border-primary hover:bg-selection " +
		"tint-foreground tint-primary-foreground tint-muted-foreground " +
		"tint-primary tint-destructive tint-success tint-warning tint-info tint-purple"
	).split(" "),
);

function expectWhitelisted(value: string): void {
	expect(HEX_PATTERN.test(value)).toBe(false);
	for (const token of value.split(" ")) {
		expect(WHITELIST.has(token)).toBe(true);
	}
}

test("ICON_NAMES is exactly the seven shipped icons with path data and assets", () => {
	expect(ICON_NAMES).toEqual([
		"x",
		"chevronDown",
		"chevronRight",
		"plus",
		"check",
		"externalLink",
		"gitBranch",
	]);
	expect(ICON_NAMES.length).toBe(7);
	for (const name of ICON_NAMES) {
		const pathData = ICON_PATH_DATA[name];
		expect(typeof pathData).toBe("string");
		expect(pathData.length > 0).toBe(true);
		expect(pathData.includes("<path")).toBe(true);
		const asset = ICON_ASSETS[name];
		expect(typeof asset.url).toBe("string");
		expect(asset.url.length > 0).toBe(true);
		expect(asset.size.width).toBe(24);
		expect(asset.size.height).toBe(24);
	}
});

test("iconTintClass maps every tint to a whitelisted tint token class", () => {
	const tints: IconTint[] = [
		"foreground",
		"primary-foreground",
		"muted-foreground",
		"primary",
		"destructive",
		"success",
		"warning",
		"info",
		"purple",
	];
	for (const tint of tints) {
		expect(iconTintClass(tint)).toBe("tint-" + tint);
		expectWhitelisted(iconTintClass(tint));
	}
});

test("button variant, size and composed classes use whitelist tokens only", () => {
	const variants: ButtonVariant[] = ["primary", "outline", "ghost", "danger"];
	const sizes: ButtonSize[] = ["sm", "md", "icon"];
	for (const variant of variants) {
		expectWhitelisted(buttonVariantClass(variant));
	}
	for (const size of sizes) {
		expectWhitelisted(buttonSizeClass(size));
	}
	for (const variant of variants) {
		for (const size of sizes) {
			expectWhitelisted(buttonClass(variant, size));
		}
	}
	expect(buttonVariantClass("primary").includes("bg-primary")).toBe(true);
	expect(buttonVariantClass("primary").includes("text-primary-foreground")).toBe(true);
	expect(buttonVariantClass("outline").includes("bg-surface")).toBe(true);
	expect(buttonVariantClass("danger").includes("text-destructive")).toBe(true);
	expect(buttonSizeClass("icon")).toBe("p-1.5");
	expect(buttonIconTint("primary")).toBe("primary-foreground");
	expect(buttonIconTint("danger")).toBe("destructive");
	expect(buttonIconTint("ghost")).toBe("foreground");
	expect(buttonIconTint("outline")).toBe("foreground");
});

test("badge tone classes use whitelist tokens only and map icon tints", () => {
	const tones: BadgeTone[] = [
		"default",
		"primary",
		"success",
		"warning",
		"error",
		"muted",
		"purple",
	];
	for (const tone of tones) {
		expectWhitelisted(badgeToneClass(tone));
		expectWhitelisted(badgeTextClass(tone));
		expectWhitelisted(badgeClass(tone));
		expectWhitelisted(iconTintClass(badgeIconTint(tone)));
	}
	expect(badgeToneClass("default").includes("bg-surface")).toBe(true);
	expect(badgeToneClass("primary").includes("bg-primary")).toBe(true);
	expect(badgeToneClass("primary").includes("border-primary")).toBe(true);
	expect(badgeTextClass("error")).toBe("text-destructive");
	expect(badgeIconTint("error")).toBe("destructive");
	expect(badgeIconTint("purple")).toBe("purple");
	expect(badgeIconTint("muted")).toBe("muted-foreground");
});

test("surface tone classes use whitelist tokens only", () => {
	const tones: SurfaceTone[] = ["surface", "card", "background"];
	for (const tone of tones) {
		expectWhitelisted(surfaceToneClass(tone));
		expectWhitelisted(surfaceClass(tone));
	}
	expect(surfaceToneClass("surface")).toBe("bg-surface");
	expect(surfaceToneClass("card")).toBe("bg-card");
	expect(surfaceToneClass("background")).toBe("bg-background");
});

test("context menu popup and item classes use whitelist tokens only", () => {
	expectWhitelisted(contextMenuPopupClass());
	expect(contextMenuPopupClass()).toBe("bg-popover border border-border rounded-md p-1");
	expect(contextMenuPopupClass("bg-surface")).toBe("bg-surface");
	expectWhitelisted(menuItemClass());
	expectWhitelisted(menuItemClass(true));
	expect(menuItemClass().includes("text-foreground")).toBe(true);
	expect(menuItemClass(true).includes("text-muted-foreground")).toBe(true);
});

test("collapsibleChevron flips with open state", () => {
	expect(collapsibleChevron(true)).toBe("chevronDown");
	expect(collapsibleChevron(false)).toBe("chevronRight");
});
