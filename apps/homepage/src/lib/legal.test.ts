import { describe, expect, it } from "vitest";
import { LEGAL_LINKS } from "../../../desktop/src/lib/legalLinks";
import { allLegal } from "./content";
import { FOOTER_LINKS, findLegal, legalPage, parseLegal } from "./legal";

const PRIVACY = `---
title: Privacy policy
description: What moonlet collects.
updated: 2026-12-03
---

## Summary

Nothing.
`;

describe("parseLegal", () => {
  it("reads a page's title, description and last-updated date, and names it after its file", () => {
    expect(parseLegal("privacy.md", PRIVACY)).toEqual({
      slug: "privacy",
      title: "Privacy policy",
      description: "What moonlet collects.",
      updated: "2026-12-03",
      body: "\n## Summary\n\nNothing.\n",
    });
  });

  it("fails with the file's name when the title or a YYYY-MM-DD updated date is missing", () => {
    expect(() => parseLegal("terms.md", "---\nupdated: 2026-12-03\n---\nText")).toThrow(
      "content/legal/terms.md: front matter needs a title",
    );
    expect(() => parseLegal("terms.md", "---\ntitle: Terms\nupdated: December\n---\nText")).toThrow(
      "content/legal/terms.md: front matter needs updated: YYYY-MM-DD",
    );
  });

  it("fails on an updated date that is no day of the calendar", () => {
    expect(() => parseLegal("terms.md", '---\ntitle: Terms\nupdated: "2026-13-45"\n---\nText')).toThrow(
      "content/legal/terms.md: front matter needs updated: YYYY-MM-DD",
    );
  });

  it("fails with the file's name when a page the site links has no file", () => {
    expect(() => legalPage([], "privacy")).toThrow("content/legal/privacy.md is missing");
  });
});

describe("the legal pages in content/legal", () => {
  it("has a privacy policy, terms of use and a support page", () => {
    expect(allLegal().map((p) => p.slug).sort()).toEqual(["privacy", "support", "terms"]);
  });

  it("keeps a push notifications section in the privacy policy for X124 to fill in", () => {
    const privacy = findLegal(allLegal(), "privacy")!;
    expect(privacy.body).toMatch(/^## Push notifications$/m);
  });
});

describe("links to the legal pages", () => {
  it("puts Privacy, Terms and Support in the site footer", () => {
    expect(FOOTER_LINKS.filter(([href]) => href.startsWith("/") && href !== "/docs")).toEqual([
      ["/privacy", "Privacy"],
      ["/terms", "Terms"],
      ["/support", "Support"],
    ]);
  });

  it("gives the apps https://moonlet.sh links that land on a page the site has", () => {
    expect(LEGAL_LINKS).toEqual({
      privacy: "https://moonlet.sh/privacy",
      terms: "https://moonlet.sh/terms",
      support: "https://moonlet.sh/support",
    });
    for (const url of Object.values(LEGAL_LINKS)) {
      expect(findLegal(allLegal(), new URL(url).pathname.slice(1))).toBeDefined();
    }
  });
});
