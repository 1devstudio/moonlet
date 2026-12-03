// The site footer (X85), with the legal pages' links (X125).
import { FOOTER_LINKS } from "@/lib/legal";

export function SiteFooter() {
  return (
    <footer className="footer">
      <div className="wrap footer__in">
        <span>moonlet · MIT or Apache-2.0 · © 1devstudio</span>
        {FOOTER_LINKS.map(([href, label]) => (
          <a key={href} href={href}>{label}</a>
        ))}
      </div>
    </footer>
  );
}
