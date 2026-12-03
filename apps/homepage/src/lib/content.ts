// Reads the docs pages from content/docs at build time (X85).
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { type Doc, parseDoc } from "./docs";
import { type LegalPage, parseLegal } from "./legal";

const DIR = join(process.cwd(), "content/docs");

let cache: Doc[] | undefined;

/** Every docs page, parsed; a broken page fails the build with its file name. */
export function allDocs(): Doc[] {
  cache ??= readdirSync(DIR)
    .filter((f) => f.endsWith(".md"))
    .map((f) => parseDoc(f, readFileSync(join(DIR, f), "utf8")));
  return cache;
}

const LEGAL_DIR = join(process.cwd(), "content/legal");

let legalCache: LegalPage[] | undefined;

/** The privacy policy, terms and support page (X125), parsed. */
export function allLegal(): LegalPage[] {
  legalCache ??= readdirSync(LEGAL_DIR)
    .filter((f) => f.endsWith(".md"))
    .map((f) => parseLegal(f, readFileSync(join(LEGAL_DIR, f), "utf8")));
  return legalCache;
}
