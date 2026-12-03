// A legal page (X125): the privacy policy, terms of use or support page, in the
// docs' top bar and prose styles, one column, with the site footer.
import { REPO, renderDoc } from "@/lib/docs";
import type { LegalPage } from "@/lib/legal";
import { SiteFooter } from "./SiteFooter";

/** 2026-12-03 as "3 December 2026". */
function longDate(iso: string): string {
  return new Date(`${iso}T00:00:00Z`).toLocaleDateString("en-GB", { day: "numeric", month: "long", year: "numeric", timeZone: "UTC" });
}

export function LegalPageView({ page }: { page: LegalPage }) {
  const { html } = renderDoc(page.body);
  return (
    <div className="docs-site">
      <header className="nav">
        <div className="wrap nav__in">
          <a className="brand" href="/">
            <img className="brand__logo" src="/moonlet-icon.svg" alt="" width={32} height={32} />
            moonlet
          </a>
          <nav className="nav__links">
            <a href="/docs">Docs</a>
            <a className={page.slug === "privacy" ? "nav__here" : undefined} href="/privacy">Privacy</a>
            <a className={page.slug === "terms" ? "nav__here" : undefined} href="/terms">Terms</a>
            <a className={page.slug === "support" ? "nav__here" : undefined} href="/support">Support</a>
          </nav>
          <div className="nav__end">
            <a className="button button--primary" href={`${REPO}/releases/latest`}>Download for macOS</a>
          </div>
        </div>
      </header>
      <main className="wrap legal">
        <h1 className="doc-title">{page.title}</h1>
        {page.description && <p className="doc-lede">{page.description}</p>}
        <p className="legal__updated">Last updated {longDate(page.updated)}</p>
        <article className="chat-md doc-prose" dangerouslySetInnerHTML={{ __html: html }} />
      </main>
      <SiteFooter />
    </div>
  );
}
