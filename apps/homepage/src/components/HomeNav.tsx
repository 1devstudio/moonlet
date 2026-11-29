"use client";
// The homepage's top bar. Below 1024 px its links fold into a Menu button;
// picking a link closes the menu again.
import { useState } from "react";
import { REPO } from "@/lib/docs";

const LINKS = [
  ["#product", "Product"],
  ["#mesh", "Mesh"],
  ["#review", "Review"],
  ["#design", "Design"],
  ["#tasks", "Tasks"],
  ["#open-source", "Open source"],
  ["/docs", "Docs"],
] as const;

export function HomeNav() {
  const [open, setOpen] = useState(false);
  return (
    <header className={open ? "nav nav--open" : "nav"}>
      <div className="wrap nav__in">
        <a className="brand" href="#top"><img className="brand__logo" src="/moonlet-icon.svg" alt="" width={32} height={32} />moonlet</a>
        <nav className="nav__links" id="home-nav-links">
          {LINKS.map(([href, label]) => (
            <a key={href} href={href} onClick={() => setOpen(false)}>{label}</a>
          ))}
        </nav>
        <div className="nav__end">
          <a className="button button--ghost" href={REPO}>GitHub</a>
          <button
            className="button button--ghost nav__menu"
            aria-expanded={open}
            aria-controls="home-nav-links"
            onClick={() => setOpen((o) => !o)}
          >
            Menu
          </button>
          <a className="button button--primary" href={`${REPO}/releases/latest`}>Download for macOS</a>
        </div>
      </div>
    </header>
  );
}

/** A button that copies `text` to the clipboard and says so for two seconds. */
export function CopyButton({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <button
      className="button button--sm"
      onClick={() => {
        navigator.clipboard?.writeText(text).then(() => {
          setCopied(true);
          setTimeout(() => setCopied(false), 2000);
        });
      }}
    >
      {copied ? "Copied" : "Copy"}
    </button>
  );
}
