// The privacy policy, terms of use and support page (X125): Markdown files in
// content/legal, served at /privacy, /terms and /support.
import matter from "gray-matter";
import { REPO } from "./docs";

export interface LegalPage {
  slug: string;
  title: string;
  description: string;
  /** When the text last changed, as YYYY-MM-DD. */
  updated: string;
  body: string;
}

/** Reads one page. `file` is its name in content/legal, such as `privacy.md`. */
export function parseLegal(file: string, source: string): LegalPage {
  const { data, content } = matter(source);
  const fail = (why: string): never => {
    throw new Error(`content/legal/${file}: ${why}`);
  };
  if (typeof data.title !== "string" || !data.title) fail("front matter needs a title");
  // gray-matter reads a bare 2026-12-03 as a Date.
  const updated = data.updated instanceof Date ? data.updated.toISOString().slice(0, 10) : data.updated;
  if (typeof updated !== "string" || !/^\d{4}-\d{2}-\d{2}$/.test(updated)) fail("front matter needs updated: YYYY-MM-DD");
  return {
    slug: file.replace(/\.md$/, ""),
    title: data.title,
    description: typeof data.description === "string" ? data.description : "",
    updated,
    body: content,
  };
}

/** The page with this slug, if there is one. */
export function findLegal(pages: LegalPage[], slug: string): LegalPage | undefined {
  return pages.find((p) => p.slug === slug);
}

/** The site footer's links, on the homepage and under every docs and legal page. */
export const FOOTER_LINKS: ReadonlyArray<readonly [href: string, label: string]> = [
  ["/docs", "Docs"],
  [REPO, "GitHub"],
  [`${REPO}/releases`, "Release notes"],
  [`${REPO}/blob/main/docs/specs/README.md`, "Specs"],
  [`${REPO}/blob/main/SECURITY.md`, "Security"],
  ["/privacy", "Privacy"],
  ["/terms", "Terms"],
  ["/support", "Support"],
];
