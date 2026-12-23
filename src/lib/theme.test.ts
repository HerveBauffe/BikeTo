// The palette in app.css: text stays readable in both themes, and no component uses a
// token that nobody defines.
import { readFileSync, readdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { describe, expect, it } from "vitest";

const src = resolve(__dirname, "..");
const css = readFileSync(join(src, "app.css"), "utf8");

/** The `--name: value` pairs of the first block opened by `selector`. */
function tokens(selector: string): Record<string, string> {
  const start = css.indexOf(`${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  const block = css.slice(start, css.indexOf("}", start));
  return Object.fromEntries([...block.matchAll(/--([\w-]+):\s*([^;]+);/g)].map((m) => [m[1], m[2].trim()]));
}

function luminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}
function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

const PAIRS: [string, string[]][] = [
  ["text", ["bg", "low", "mid", "high"]],
  ["muted", ["bg", "low", "mid", "high"]],
  ["primary", ["bg", "low"]],
  ["warn", ["bg", "low"]],
  ["bad", ["bg", "low"]],
  ["on-primary", ["primary"]],
  ["on-primary-container", ["primary-container"]],
  ["on-secondary-container", ["secondary-container"]],
];

const dark = tokens(":root");
describe.each([
  ["dark", dark],
  ["light", { ...dark, ...tokens(':root[data-theme="light"]') }],
])("%s palette", (_, t) => {
  it.each(PAIRS.flatMap(([fg, bgs]) => bgs.map((bg) => [fg, bg])))("%s on %s reaches 4.5:1", (fg, bg) => {
    expect(contrast(t[fg], t[bg])).toBeGreaterThanOrEqual(4.5);
  });
});

it("every token used without a fallback is defined", () => {
  const files = (readdirSync(src, { recursive: true }) as string[]).filter((f) => /\.(svelte|css|ts)$/.test(f) && !f.endsWith(".test.ts"));
  const all = files.map((f) => readFileSync(join(src, f), "utf8")).join("\n");
  const defined = new Set([...all.matchAll(/--([\w-]+)\s*[:=]/g)].map((m) => m[1]));
  const used = new Set([...all.matchAll(/var\(--([\w-]+)\)/g)].map((m) => m[1]));
  expect([...used].filter((u) => !defined.has(u))).toEqual([]);
});
