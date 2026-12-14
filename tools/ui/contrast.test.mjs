// Checks WCAG 2.2 contrast of the design tokens in docs/ui/mockup/tokens.css.
// Run: node --test tools/ui/
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../../docs/ui/mockup/tokens.css", import.meta.url), "utf8");

function tokens(selector) {
  const block = css.match(new RegExp(`${selector}\\s*\\{([^}]*)\\}`));
  assert.ok(block, `missing block ${selector}`);
  return Object.fromEntries([...block[1].matchAll(/--([\w-]+):\s*(#[0-9a-fA-F]{6})/g)].map((m) => [m[1], m[2]]));
}

function luminance(hex) {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a, b) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

// [foreground, background, minimum ratio]; 4.5 = text, 3 = non-text UI (WCAG 1.4.3 / 1.4.11)
const pairs = [
  ["fg", "bg", 4.5],
  ["fg", "surface", 4.5],
  ["fg", "surface-raised", 4.5],
  ["fg-muted", "bg", 4.5],
  ["fg-muted", "surface", 4.5],
  ["fg-muted", "surface-raised", 4.5],
  ["on-accent", "accent", 4.5],
  ["on-primary", "primary", 4.5],
  ["on-danger", "danger", 4.5],
  ["success", "surface", 4.5],
  ["warning", "surface", 4.5],
  ["danger-text", "surface", 4.5],
  ["accent", "surface", 3],
  ["control-border", "surface", 3],
  ["focus", "bg", 3],
  ["focus", "surface", 3],
  ["stem-vocals", "surface", 3],
  ["stem-instrumental", "surface", 3],
  ["stem-drums", "surface", 3],
  ["stem-bass", "surface", 3],
  ["stem-other", "surface", 3],
  ["stem-residual", "surface", 3],
];

test("contrast helper matches WCAG reference values", () => {
  assert.equal(contrast("#000000", "#ffffff").toFixed(1), "21.0");
  assert.equal(contrast("#777777", "#ffffff").toFixed(2), "4.48");
});

for (const theme of [":root", '\\[data-theme="light"\\]']) {
  test(`theme ${theme} meets contrast minimums`, () => {
    const t = { ...tokens(":root"), ...tokens(theme) };
    for (const [fg, bg, min] of pairs) {
      assert.ok(t[fg] && t[bg], `missing token ${fg} or ${bg}`);
      const ratio = contrast(t[fg], t[bg]);
      assert.ok(ratio >= min, `${theme} ${fg} on ${bg}: ${ratio.toFixed(2)} < ${min}`);
    }
  });
}
