import { expect, test } from "nsh/test";
import { TextView } from "nsh/base";
import { linkActionFor, toneClasses } from "./markdown.ts";
import { truncateLines } from "../ui/CodeBlock.tsx";

test("linkActionFor https opens when canOpen is true", () => {
	expect(linkActionFor("https://example.com", true)).toBe("open");
});

test("linkActionFor https ignores when canOpen is false", () => {
	expect(linkActionFor("https://example.com", false)).toBe("ignore");
});

test("linkActionFor HTTPS uppercase opens when canOpen is true", () => {
	expect(linkActionFor("HTTPS://EXAMPLE.COM", true)).toBe("open");
});

test("linkActionFor HTTPS uppercase ignores when canOpen is false", () => {
	expect(linkActionFor("HTTPS://EXAMPLE.COM", false)).toBe("ignore");
});

test("linkActionFor https trims surrounding whitespace and control chars", () => {
	const url = " " + String.fromCharCode(1) + "https://example.com/path ";
	expect(linkActionFor(url, true)).toBe("open");
	expect(linkActionFor(url, false)).toBe("ignore");
});

test("linkActionFor javascript scheme is rejected", () => {
	expect(linkActionFor("javascript:alert(1)", true)).toBe("reject");
	expect(linkActionFor("javascript:alert(1)", false)).toBe("reject");
});

test("linkActionFor JaVaScRiPt mixed case is rejected", () => {
	expect(linkActionFor("JaVaScRiPt:alert(1)", true)).toBe("reject");
	expect(linkActionFor("JaVaScRiPt:alert(1)", false)).toBe("reject");
});

test("linkActionFor javascript with embedded control char is rejected", () => {
	const url = "java" + String.fromCharCode(9) + "script:alert(1)";
	expect(linkActionFor(url, true)).toBe("reject");
	const prefixed = String.fromCharCode(1) + "javascript:alert(1)";
	expect(linkActionFor(prefixed, true)).toBe("reject");
});

test("linkActionFor data scheme is rejected", () => {
	expect(linkActionFor("data:text/plain;base64,SGVsbG8=", true)).toBe("reject");
});

test("linkActionFor mailto scheme is rejected", () => {
	expect(linkActionFor("mailto:a@b.c", true)).toBe("reject");
});

test("linkActionFor file and tel schemes are rejected", () => {
	expect(linkActionFor("file:///etc/hosts", true)).toBe("reject");
	expect(linkActionFor("tel:+15551234567", true)).toBe("reject");
});

test("linkActionFor http scheme is rejected", () => {
	expect(linkActionFor("http://example.com", true)).toBe("reject");
	expect(linkActionFor("http://127.0.0.1:8080/x", true)).toBe("reject");
	expect(linkActionFor("http://127.0.0.1:8080/x", false)).toBe("reject");
});

test("linkActionFor protocol-relative url is rejected", () => {
	expect(linkActionFor("//example.com/path", true)).toBe("reject");
	expect(linkActionFor("//example.com/path", false)).toBe("reject");
});

test("linkActionFor anchor is ignore-anchor", () => {
	expect(linkActionFor("#anchor", true)).toBe("ignore-anchor");
	expect(linkActionFor("#anchor", false)).toBe("ignore-anchor");
});

test("linkActionFor footnote anchor is ignore-anchor", () => {
	expect(linkActionFor("#footnote-label", true)).toBe("ignore-anchor");
});

test("linkActionFor absolute relative path is rejected", () => {
	expect(linkActionFor("/relative/path", true)).toBe("reject");
	expect(linkActionFor("/relative/path", false)).toBe("reject");
});

test("linkActionFor bare relative path is rejected", () => {
	expect(linkActionFor("relative/path", true)).toBe("reject");
	expect(linkActionFor("foo/bar", true)).toBe("reject");
	expect(linkActionFor("foo/bar", false)).toBe("reject");
	expect(linkActionFor("", true)).toBe("reject");
});

test("toneClasses default is undefined", () => {
	expect(toneClasses("default")).toBe(undefined);
	expect(toneClasses()).toBe(undefined);
	expect(toneClasses(undefined)).toBe(undefined);
});

test("toneClasses onPrimary maps every part to primary-foreground", () => {
	const classes = toneClasses("onPrimary");
	expect(classes).toEqual({
		root: "text-primary-foreground",
		paragraph: "text-primary-foreground",
		code: "text-primary-foreground",
		link: "text-primary-foreground",
	});
	expect(classes?.root).toBe("text-primary-foreground");
	expect(classes?.paragraph).toBe("text-primary-foreground");
	expect(classes?.code).toBe("text-primary-foreground");
	expect(classes?.link).toBe("text-primary-foreground");
});

test("truncateLines without maxLines keeps all lines", () => {
	expect(truncateLines("a\nb\nc")).toEqual({ shown: "a\nb\nc", hiddenLines: 0 });
});

test("truncateLines with maxLines above line count keeps all lines", () => {
	expect(truncateLines("a\nb", 5)).toEqual({ shown: "a\nb", hiddenLines: 0 });
});

test("truncateLines truncates and counts hidden lines", () => {
	expect(truncateLines("a\nb\nc\nd", 2)).toEqual({ shown: "a\nb", hiddenLines: 2 });
});

test("truncateLines handles empty text", () => {
	expect(truncateLines("")).toEqual({ shown: "", hiddenLines: 0 });
	expect(truncateLines("", 3)).toEqual({ shown: "", hiddenLines: 0 });
});

test("TextView.parse rich sample contains the native block types", () => {
	const fence = String.fromCharCode(96, 96, 96);
	const sample =
		"# Head\n\nPara **bold** and [ok](https://example.com)\n\n- one\n- two\n\n> quoted\n\n" +
		fence + "ts\nlet x = 1;\n" + fence + "\n\n---\n\n| A | B |\n| --- | --- |\n| 1 | 2 |\n";
	const doc = TextView.parse(sample);
	const types = doc.blocks.map((b) => b.type);
	expect(types.includes("heading")).toBe(true);
	expect(types.includes("paragraph")).toBe(true);
	expect(types.includes("list")).toBe(true);
	expect(types.includes("blockquote")).toBe(true);
	expect(types.includes("codeBlock")).toBe(true);
	expect(types.includes("rule")).toBe(true);
	expect(types.includes("table")).toBe(true);
});