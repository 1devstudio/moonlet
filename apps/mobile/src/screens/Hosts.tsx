// Hosts (X40): the paired Macs and the SSH hosts reached through them, pairing
// another Mac, and the phone's notification and Face ID settings. Its foot
// links the privacy policy, terms and support page (X125).

import { useEffect, useState } from "react";
import { Check, ExternalLink, Laptop, LogOut, QrCode, RotateCw, Server } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { LEGAL_LINKS } from "@desktop/lib/legalLinks";
import { ROW_STYLES, rowStyle } from "@desktop/lib/sessionRows";
import { type NotifyKey, forgetMac, reconnect, showScreen, updateSettings, useApp } from "../lib/app";
import { hostMeta, hostRoute, hostWord } from "../lib/hosts";
import { inDemo, leaveDemo } from "../lib/demo";
import { HOST_COLOR } from "../lib/palette";
import { Btn, StateGlyph, Switch, Title, cx } from "../components/ui";


const TOGGLES: { key: NotifyKey; label: string; state: "blocked" | "done" | "error" | "idle" }[] = [
  { key: "blocked", label: "An agent needs input", state: "blocked" },
  { key: "done", label: "An agent finishes", state: "done" },
  { key: "error", label: "An agent fails", state: "error" },
  { key: "checks", label: "PR checks fail", state: "idle" },
];

export function HostsScreen() {
  const hosts = useApp((s) => s.hosts);
  const seen = useApp((s) => s.seen);
  const data = useApp((s) => s.data);
  const settings = useApp((s) => s.settings);
  const [now, setNow] = useState(Date.now());
  useEffect(() => {
    const t = setInterval(() => setNow(Date.now()), 30_000);
    return () => clearInterval(t);
  }, []);
  const list = Object.values(hosts).sort((a, b) => (a.mac === b.mac ? Number(!!a.via) - Number(!!b.via) : a.mac.localeCompare(b.mac)));

  return (
    <div className="scroll h-full">
      <Title>Hosts</Title>
      <div className="flex flex-col gap-2.5 px-4 pt-4 pb-6">
        {list.map((h) => {
          const word = hostWord(h.status);
          const d = data[h.id];
          const sessions = d?.sessions.filter((s) => !s.archived).length ?? 0;
          const terminals = d ? Object.keys(d.terminals).length : 0;
          return (
            <div key={h.id} className="flex gap-3 rounded-[14px] border border-border bg-panel p-3.5">
              <span className="flex h-9 w-9 flex-none items-center justify-center rounded-[10px] bg-raised text-muted">{h.via ? <Server size={18} /> : <Laptop size={18} />}</span>
              <div className="flex min-w-0 flex-1 flex-col gap-1">
                <div className="flex items-center gap-2 large-text:flex-wrap">
                  <span className="truncate ui-text-15 font-semibold large-text:basis-full">{h.label}</span>
                  <span className="h-[7px] w-[7px] flex-none rounded-full" style={{ background: HOST_COLOR[word] }} />
                  <span className="ui-text-12.5" style={{ color: HOST_COLOR[word] }}>
                    {word}
                  </span>
                </div>
                <span className="ui-text-12.5 text-muted">{hostRoute({ status: h.status, via: h.via }, seen[h.id] ?? { latencyMs: null, lastSeen: null }, now)}</span>
                {h.message && word === "offline" && <span className="ui-text-12 text-faint">{h.message}</span>}
                <span className="font-mono ui-text-11.5 text-faint">{hostMeta(h.daemon_version, sessions, terminals)}</span>
                {(word === "offline" || !h.via) && (
                  <div className="mt-1.5 flex gap-2">
                    {word === "offline" && (
                      <Btn className="h-9 scaled-text:h-auto scaled-text:min-h-9 rounded-[9px] chrome-text-13.5" onClick={() => void reconnect(h.id)}>
                        <RotateCw size={13} /> Reconnect
                      </Btn>
                    )}
                    {!h.via && <ForgetButton id={h.mac} name={h.label} />}
                  </div>
                )}
              </div>
            </div>
          );
        })}

        {inDemo() ? (
          // The demo's way out (X123): back to pairing a real Mac.
          <HostAction Icon={LogOut} title="Leave the demo" line="Back to pairing your own Mac" onClick={() => leaveDemo()} />
        ) : (
          <HostAction Icon={QrCode} title="Pair a Mac" line="On the Mac: Settings › Phones › Pair a phone" onClick={() => showScreen({ kind: "pair" })} />
        )}

        <div className="eyebrow mt-3">Notify me when</div>
        <div className="flex flex-col rounded-[14px] border border-border bg-panel">
          {TOGGLES.map((t) => (
            <Switch
              key={t.key}
              label={t.label}
              on={!settings.notifyOff.includes(t.key)}
              onChange={(on) => updateSettings({ notifyOff: on ? settings.notifyOff.filter((k) => k !== t.key) : [...settings.notifyOff, t.key] })}
            >
              <span className="flex w-2.5 justify-center">
                <StateGlyph state={t.state} />
              </span>
            </Switch>
          ))}
        </div>
        <div className="flex flex-col rounded-[14px] border border-border bg-panel">
          <Switch label="Require Face ID to allow" on={settings.faceId} onChange={(faceId) => updateSettings({ faceId })} />
        </div>
        <span className="ui-text-12.5 leading-[1.45] text-faint">Allowing a tool, approving a plan or letting an agent read a terminal asks for Face ID first. Notifications arrive once push notifications are set up for this app.</span>

        {/* How Sessions shows each session's task, as Settings › Appearance does on the Mac (X48, X118). */}
        <div className="eyebrow mt-3">Session rows</div>
        <div role="radiogroup" aria-label="Session rows" className="flex flex-col rounded-[14px] border border-border bg-panel">
          {ROW_STYLES.map((o) => {
            const on = rowStyle(settings.sessionRows) === o.id;
            return (
              <button key={o.id} type="button" role="radio" aria-checked={on} onClick={() => updateSettings({ sessionRows: o.id })} className="flex min-h-[56px] w-full items-center gap-2.5 border-b border-border px-3.5 py-2 text-left last:border-b-0">
                <span className="flex flex-1 flex-col gap-0.5">
                  <span className="ui-text-14.5">{o.label}</span>
                  <span className="ui-text-12.5 text-muted">{o.hint}</span>
                </span>
                {on && <Check size={18} className="flex-none text-accent" />}
              </button>
            );
          })}
        </div>

        <div className="eyebrow mt-3">About</div>
        <div className="flex flex-col rounded-[14px] border border-border bg-panel">
          {ABOUT.map(([label, url]) => (
            <button key={url} type="button" onClick={() => void openUrl(url).catch(console.error)} className="flex min-h-12 w-full items-center gap-2.5 border-b border-border px-3.5 text-left last:border-b-0">
              <span className="flex-1 ui-text-14.5">{label}</span>
              <ExternalLink size={15} className="flex-none text-faint" />
            </button>
          ))}
        </div>
        <span className="ui-text-12.5 leading-[1.45] text-faint">moonlet collects no data. The app talks to your own Macs over Tailscale, and loads project pictures from GitHub.</span>
      </div>
    </div>
  );
}

const ABOUT = [
  ["Privacy policy", LEGAL_LINKS.privacy],
  ["Terms of use", LEGAL_LINKS.terms],
  ["Support", LEGAL_LINKS.support],
] as const;

function ForgetButton({ id, name }: { id: string; name: string }) {
  const [sure, setSure] = useState(false);
  return (
    <Btn tone={sure ? "secondary" : "ghost"} className={cx("h-9 scaled-text:h-auto scaled-text:min-h-9 rounded-[9px] chrome-text-13.5", sure && "text-error")} onClick={() => (sure ? void forgetMac(id) : setSure(true))}>
      {sure ? `Forget ${name}` : "Forget"}
    </Btn>
  );
}

/** The dashed row under the hosts: Pair a Mac, or Leave the demo. */
function HostAction({ Icon, title, line, onClick }: { Icon: typeof QrCode; title: string; line: string; onClick: () => void }) {
  return (
    <button type="button" onClick={onClick} className="flex min-h-14 items-center gap-3 rounded-[14px] border border-dashed border-border-strong px-3.5 text-left">
      <Icon size={20} className="text-muted" />
      <span className="flex flex-1 flex-col gap-0.5">
        <span className="ui-text-15 font-medium">{title}</span>
        <span className="ui-text-12.5 text-muted">{line}</span>
      </span>
    </button>
  );
}
