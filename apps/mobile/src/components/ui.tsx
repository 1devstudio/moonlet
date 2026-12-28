// Small building blocks of the phone screens.

import type { ButtonHTMLAttributes, ReactNode } from "react";
import { cx } from "../lib/cx";
import moon from "../assets/moon.svg?raw";

export { AgentIcon, DiffStat, StateGlyph } from "@desktop/components/ui";
export { cx };

type Tone = "primary" | "secondary" | "ghost";

/** A 44-point tall button, the design's three kinds. */
export function Btn({ tone = "secondary", className, ...rest }: ButtonHTMLAttributes<HTMLButtonElement> & { tone?: Tone }) {
  return (
    <button
      type="button"
      {...rest}
      className={cx(
        "flex h-11 items-center justify-center gap-1.5 rounded-[10px] px-3 chrome-text-14.5 disabled:opacity-40 scaled-text:h-auto scaled-text:min-h-11 scaled-text:py-1 scaled-text:[.flex-col>&]:shrink-0",
        tone === "primary" && "bg-fg font-semibold text-bg",
        tone === "secondary" && "border border-border-strong bg-raised text-fg",
        tone === "ghost" && "bg-transparent text-muted",
        className,
      )}
    />
  );
}

/** The design's switch: 44 × 26, clay when on. */
export function Switch({ on, onChange, label, children }: { on: boolean; onChange: (on: boolean) => void; label: string; children?: ReactNode }) {
  return (
    <button type="button" role="switch" aria-checked={on} aria-label={label} onClick={() => onChange(!on)} className="flex min-h-[50px] w-full items-center gap-2.5 border-b border-border px-3.5 text-left last:border-b-0">
      {children}
      <span className="flex-1 chrome-text-14.5">{label}</span>
      <span className={cx("relative h-[26px] w-[44px] flex-none rounded-full transition-colors", on ? "bg-accent" : "bg-border-strong")}>
        <span className={cx("absolute top-[3px] h-5 w-5 rounded-full bg-fg transition-all", on ? "left-[21px]" : "left-[3px]")} />
      </span>
    </button>
  );
}

/** A screen title at the top of a tab. */
export function Title({ children, icon, right, below }: { children: ReactNode; icon?: ReactNode; right?: ReactNode; below?: ReactNode }) {
  return (
    <div className="flex flex-col gap-1.5 px-4" style={{ paddingTop: "calc(var(--safe-top) + 14px)" }}>
      <div className="flex items-center gap-2.5 large-text:flex-wrap">
        {icon}
        <h1 className="m-0 chrome-text-28 font-semibold tracking-[-0.01em]">{children}</h1>
        <span className="flex-1" />
        {right}
      </div>
      {below}
    </div>
  );
}

/** moonlet's ringed moon (src/assets/moon.svg), the desktop icon without its square. */
export function Moon({ size = 22 }: { size?: number }) {
  return <span aria-hidden="true" className="inline-block leading-none [&>svg]:h-full [&>svg]:w-full" style={{ width: size, height: size }} dangerouslySetInnerHTML={{ __html: moon }} />;
}
