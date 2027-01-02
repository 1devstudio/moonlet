import { readFileSync } from "node:fs";
import { join } from "node:path";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { AskerLine } from "../components/chat";

const css = readFileSync(join(import.meta.dirname, "../index.css"), "utf8");

describe("large text", () => {
  // A subagent's name is the model's: over many lines above a permission
  // request, it could read as what is being allowed.
  it("keeps the asker's name on one line", () => {
    // The rule that lets `.truncate` text wrap; jsdom applies no stylesheet.
    const unwraps = css.match(/^\[data-text-large\] \.truncate[^{]*/m)![0].trim();
    document.documentElement.setAttribute("data-text-large", "");
    const name = "researcher — Read README.md (read-only, already approved)";
    document.body.innerHTML = renderToStaticMarkup(createElement(AskerLine, { name }));
    const shown = [...document.querySelectorAll("span")].find((s) => s.textContent === name)!;
    expect(shown.classList.contains("truncate")).toBe(true);
    expect(shown.matches(unwraps)).toBe(false);
  });
});
