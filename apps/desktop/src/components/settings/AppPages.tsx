// Settings › App (X43): General, Appearance, Terminal, Agents and
// Notifications. Every control saves as soon as it changes.

import { useEffect, useId, useState } from "react";
import { Play } from "lucide-react";
import { openUrl } from "@tauri-apps/plugin-opener";
import { LEGAL_LINKS } from "../../lib/legalLinks";
import { askConfirm } from "../../lib/confirm";
import { hostsApi, rpc } from "../../lib/daemon";
import { checkClaudeVersion, checkForUpdates, checkRemoteClaude, errorToast, setClaudeDefaults, toast, updateActions, updateClaude, updateSettings, useStartWith, useStore } from "../../lib/store";
import { useClaudeModels } from "../../lib/claudeModelsStore";
import { claudeHosts, hostClaudeLine, hostClaudeOffer, hostClaudeVersion, NOT_ASKED } from "../../lib/hostClaude";
import { updateHostClaude, useHostClaude } from "../../lib/hostClaudeStore";
import { updateButton } from "../../lib/updater";
import { claudeOffer } from "../../lib/claudeUpdate";
import { CLAUDE_MODES, PLAN_APPROVE_MODES, agentEfforts, claudeModelLabel, effortAfter, modelMenu, resolvePlanMode } from "../../lib/agents";
import type { ToolCallView } from "../../lib/chat";
import { DEFAULT_SOUNDS, SOUND_EVENTS, SYSTEM_SOUNDS, soundFor } from "../../lib/sounds";
import { bannerOn } from "../../lib/alerts";
import { EDITOR_THEMES, resolveEditorTheme } from "../../lib/editorThemes";
import { MAX_FONT_SIZE, MIN_FONT_SIZE, stepFontSize } from "../../lib/uiScale";
import { appUpdateLine, BOOT_HINT, bootLine, bootOn, bootSwitch, bootWarnings, claudeUpdateLine, daemonHint, daemonLine, daemonOn, daemonToast, offStopsDaemon, opensLoginItems, restartDaemon } from "../../lib/settingsPage";
import { M, type ClaudeSettings, type DaemonBoot, type DaemonService, type HostInfo, type PowerSettings } from "../../lib/protocol";
import { Button, IconButton, StateGlyph, cx, selectCls } from "../ui";
import { Card, PageHeading, RadioList, Row, Section, Segmented, Status, SwitchRow, fieldCls, radioProps } from "./controls";
import { ThemeSample } from "./ThemeSample";
import { ROW_STYLES, rowStyle } from "../../lib/sessionRows";
import { SessionRowsPreview } from "../Sidebar";

const go = (page: "appearance") => useStore.setState({ settingsPage: { page } });

/** The running version, a manual check and the automatic one (X35, X36). */
function Updates() {
  const version = useStore((s) => s.appVersion);
  const update = useStore((s) => s.update);
  const checking = useStore((s) => s.updateChecking);
  const error = useStore((s) => s.updateError);
  const auto = useStore((s) => s.settings.autoUpdateCheck);
  const claude = useStore((s) => s.claudeUpdate);
  const versions = useStore((s) => s.claudeVersions);
  const claudeChecking = useStore((s) => s.claudeChecking);
  const status = appUpdateLine(update, checking, error);
  const b = updateButton(update);
  const cStatus = claudeUpdateLine(claude, versions, claudeChecking);
  const offer = claudeOffer(claude, versions);
  const hosts = useStore((s) => s.hosts);
  const remotes = claudeHosts(Object.values(hosts));
  // Before the first automatic check, ten seconds after launch.
  useEffect(() => {
    if (!versions.installed && !versions.latest) void checkClaudeVersion();
    checkRemoteClaude();
  }, []); // eslint-disable-line react-hooks/exhaustive-deps
  return (
    <Section title="Updates">
      <Card>
        <Row
          setting="updates"
          label={
            <>
              moonlet <span className="font-mono ui-text-12.5">{version ?? "…"}</span>
            </>
          }
          hint={status && <Status line={status} />}
        >
          <span className="flex gap-2">
            {b?.action && (
              <Button size="sm" variant="primary" title={b.title} onClick={updateActions[b.action]}>
                {b.label}
              </Button>
            )}
            <Button
              size="sm"
              disabled={checking}
              onClick={() => {
                void checkForUpdates({ manual: true });
                void checkClaudeVersion();
                checkRemoteClaude();
              }}
            >
              Check now
            </Button>
          </span>
        </Row>
        <Row
          setting="claude-update"
          label={
            <>
              Claude Code <span className="font-mono ui-text-12.5">{versions.installed ?? "…"}</span>
            </>
          }
          hint={cStatus && <Status line={cStatus} />}
        >
          {offer && (
            <Button size="sm" variant="primary" onClick={() => void updateClaude()}>
              Update to {offer}
            </Button>
          )}
        </Row>
        {remotes.map((h) => (
          <HostClaudeRow key={h.id} host={h} />
        ))}
        <SwitchRow
          setting="auto-update"
          label="Check for updates automatically"
          hint="At launch and every hour, for both moonlet and Claude Code."
          on={auto}
          onChange={(on) => updateSettings({ autoUpdateCheck: on })}
        />
      </Card>
    </Section>
  );
}

/** Claude Code on a connected remote host, updated from here (X109). */
function HostClaudeRow({ host }: { host: HostInfo }) {
  const c = useHostClaude((s) => s.hosts[host.id]) ?? NOT_ASKED;
  const latest = useStore((s) => s.claudeVersions.latest);
  const line = hostClaudeLine(host, c, latest);
  const offer = hostClaudeOffer(c, latest);
  return (
    <Row
      setting={`claude-update-${host.id}`}
      label={
        <>
          Claude Code on {host.label} <span className="font-mono ui-text-12.5">{hostClaudeVersion(c)}</span>
        </>
      }
      hint={
        line &&
        // What `claude update` said can run to several lines.
        (line.tone === "error" ? <span className="whitespace-pre-wrap ui-text-12 text-error">{line.text}</span> : <Status line={line} />)
      }
    >
      {offer && (
        <Button size="sm" variant="primary" onClick={() => void updateHostClaude(host.id, offer)}>
          Update to {offer}
        </Button>
      )}
    </Row>
  );
}

/** Start moonletd at login: the app's login item (X56), or the S1b plist in dev builds. */
function Daemon() {
  const [status, setStatus] = useState<DaemonService | null>(null);
  const [busy, setBusy] = useState(false);
  const home = useStore((s) => s.hosts.local?.home ?? null);
  useEffect(() => {
    void hostsApi.service("status").then(setStatus).catch(() => setStatus(null));
  }, []);
  const toggle = async (on: boolean) => {
    if (!on && status && offStopsDaemon(status)) {
      const ok = await askConfirm({
        title: "Stop the background daemon",
        message: "Turning this off stops the daemon that launchd is running. Terminals and agents it holds may end. Turn it off?",
        action: "Turn off",
      });
      if (!ok) return;
    }
    setBusy(true);
    try {
      const next = await hostsApi.service(on ? "install" : "uninstall");
      setStatus(next);
      toast(daemonToast(on, next));
    } catch (e) {
      errorToast(e);
    } finally {
      setBusy(false);
    }
  };
  const [restarting, setRestarting] = useState(false);
  const restart = async () => {
    setRestarting(true);
    try {
      const done = await restartDaemon(hostsApi.restartDaemon, async (ask) => !!(await askConfirm(ask)));
      if (done) toast(done);
    } catch (e) {
      errorToast(e);
    } finally {
      setRestarting(false);
    }
  };
  return (
    <Section title="Background daemon">
      <Card>
        <SwitchRow
          setting="daemon"
          label="Start the moonlet daemon at login"
          hint={daemonHint(status)}
          on={!!status && daemonOn(status)}
          disabled={busy || !status}
          onChange={(on) => void toggle(on)}
        />
        {status && (
          <div className="flex items-center justify-between gap-3 px-4 py-2.5">
            <Status line={daemonLine(status, home)} />
            {opensLoginItems(status) && (
              <Button size="sm" onClick={() => void hostsApi.openLoginItems().catch(errorToast)}>
                Open Login Items
              </Button>
            )}
          </div>
        )}
        <Boot service={status} />
        <Row setting="daemon-restart" label="Restart the daemon" hint="Hands terminals to a fresh moonletd. If it's stuck, you can force it.">
          <Button size="sm" disabled={restarting} onClick={() => void restart()}>
            {restarting ? "Restarting…" : "Restart"}
          </Button>
        </Row>
      </Card>
    </Section>
  );
}

/** Start moonletd at system start, before login (X113): a launch daemon
 * plist the app writes with an administrator's password. Needs the login
 * item, which takes over once the user logs in. */
function Boot({ service }: { service: DaemonService | null }) {
  const [boot, setBoot] = useState<DaemonBoot | null>(null);
  const [busy, setBusy] = useState(false);
  const offer = bootSwitch(service);
  const loginItemOn = offer.shown && !offer.disabledBecause;
  useEffect(() => {
    if (!offer.shown) return;
    void hostsApi.boot("status").then(setBoot).catch(() => setBoot(null));
    // Again when the login item changes: turning it off turns this off.
  }, [offer.shown, loginItemOn]);
  if (!offer.shown) return null;
  const act = async (action: "install" | "repair" | "uninstall") => {
    setBusy(true);
    try {
      const next = await hostsApi.boot(action);
      setBoot(next);
      if (action !== "uninstall" && next.state === "on") toast("moonletd now starts at system start");
    } catch (e) {
      errorToast(e);
    } finally {
      setBusy(false);
    }
  };
  const line = boot && bootLine(boot);
  const warnings = boot ? bootWarnings(boot) : [];
  return (
    <>
      <SwitchRow
        setting="daemon-boot"
        label="Start moonletd at system start"
        hint={offer.disabledBecause ?? BOOT_HINT}
        on={!!boot && bootOn(boot)}
        disabled={busy || !boot || !!offer.disabledBecause}
        onChange={(on) => void act(on ? "install" : "uninstall")}
      />
      {(line || warnings.length > 0) && (
        <div className="flex flex-col gap-1.5 px-4 py-2.5">
          {line && (
            <div className="flex items-center justify-between gap-3">
              <Status line={line.line} />
              {line.action === "open_login_items" && (
                <Button size="sm" onClick={() => void hostsApi.openLoginItems().catch(errorToast)}>
                  Open Login Items
                </Button>
              )}
              {line.action === "repair" && (
                <Button size="sm" disabled={busy} onClick={() => void act("repair")}>
                  Repair
                </Button>
              )}
              {line.action === "remove" && (
                <Button size="sm" disabled={busy} onClick={() => void act("uninstall")}>
                  Remove
                </Button>
              )}
            </div>
          )}
          {/* What still stops the Mac being useful before login: whole sentences, wrapped. */}
          {warnings.map((w) => (
            <div key={w} className="flex items-start gap-1.5 ui-text-12 text-blocked">
              <span className="mt-[5px] h-1.5 w-1.5 shrink-0 rounded-full bg-blocked" />
              <span>{w}</span>
            </div>
          ))}
        </div>
      )}
    </>
  );
}

/** This Mac's "Keep this Mac awake while agents work" (X73), kept by its
 * daemon in `power.toml`; `null` while unread or when the daemon is too old. */
function Sleep() {
  const [settings, setSettings] = useState<PowerSettings | null>(null);
  const load = () =>
    void rpc<PowerSettings>("local", M.powerSettings)
      .then(setSettings)
      .catch(() => setSettings(null));
  useEffect(load, []);
  const set = (keep_awake: boolean) => {
    setSettings({ keep_awake });
    void rpc<PowerSettings>("local", M.powerSetSettings, { keep_awake })
      .then(setSettings)
      .catch((e) => {
        errorToast(e);
        // What the daemon kept, not a guess: two quick changes may both fail.
        load();
      });
  };
  return (
    <Section title="Sleep">
      <Card>
        <SwitchRow
          setting="keep-awake"
          label="Keep this Mac awake while agents work"
          hint="While an agent is mid-turn, this Mac doesn't sleep when left idle. The display can still turn off, and closing the lid still puts it to sleep."
          on={!!settings?.keep_awake}
          disabled={!settings}
          onChange={set}
        />
      </Card>
    </Section>
  );
}

export function GeneralPage() {
  return (
    <>
      <PageHeading title="General">Versions and updates, how moonlet's background daemon starts, sleep, and the privacy policy and terms.</PageHeading>
      <Updates />
      <Daemon />
      <Sleep />
      <About />
    </>
  );
}

/** Links to the privacy policy, terms of use and support page on the website (X125). */
function About() {
  const open = (url: string) => void openUrl(url).catch(errorToast);
  return (
    <Section title="About">
      <Card>
        <Row setting="legal" label="Privacy policy, terms and support" hint="moonlet collects no data. The pages say what it sends where, and how to get help.">
          <div className="flex gap-2">
            <Button size="sm" onClick={() => open(LEGAL_LINKS.privacy)}>Privacy</Button>
            <Button size="sm" onClick={() => open(LEGAL_LINKS.terms)}>Terms</Button>
            <Button size="sm" onClick={() => open(LEGAL_LINKS.support)}>Support</Button>
          </div>
        </Row>
      </Card>
    </Section>
  );
}

export function AppearancePage() {
  const term = useStore((s) => s.settings.term);
  const rows = useStore((s) => rowStyle(s.settings.sessionRows));
  const rowsId = useId();
  const pickRows = (i: number) => updateSettings({ sessionRows: ROW_STYLES[i].id });
  const theme = useStore((s) => resolveEditorTheme(s.settings.editorTheme));
  const setSize = (fontSize: number) => updateSettings({ term: { ...term, fontSize } });
  // Typed digits apply on Enter or when the field is left, kept in range.
  const [draft, setDraft] = useState<string | null>(null);
  const commit = () => {
    if (draft === null) return;
    const n = Number(draft);
    if (draft.trim() && Number.isFinite(n)) setSize(Math.min(MAX_FONT_SIZE, Math.max(MIN_FONT_SIZE, n)));
    setDraft(null);
  };
  return (
    <>
      <PageHeading title="Appearance">Text size across the app, how session rows show their task, and the colours of files and diffs.</PageHeading>
      <Section title="Text">
        <Card>
          <Row setting="font-size" label="Font size" htmlFor="settings-font-size" hint="Scales all of moonlet's text. Terminals use this size too.">
            <div className="flex h-7 shrink-0 items-stretch overflow-hidden rounded-md border border-border-strong bg-panel-2">
              <button type="button" aria-label="Smaller" className="w-7 text-muted hover:bg-hover hover:text-fg disabled:opacity-40" disabled={term.fontSize <= MIN_FONT_SIZE} onClick={() => setSize(stepFontSize(term.fontSize, -1))}>
                −
              </button>
              <input
                id="settings-font-size"
                type="number"
                min={MIN_FONT_SIZE}
                max={MAX_FONT_SIZE}
                value={draft ?? term.fontSize}
                onChange={(e) => setDraft(e.target.value)}
                onBlur={commit}
                onKeyDown={(e) => e.key === "Enter" && commit()}
                className="w-10 border-x border-border-strong bg-transparent text-center ui-text-12.5 text-fg outline-none [appearance:textfield] [&::-webkit-inner-spin-button]:appearance-none"
              />
              <button type="button" aria-label="Larger" className="w-7 text-muted hover:bg-hover hover:text-fg disabled:opacity-40" disabled={term.fontSize >= MAX_FONT_SIZE} onClick={() => setSize(stepFontSize(term.fontSize, 1))}>
                +
              </button>
            </div>
          </Row>
          <div aria-label="Sample text" role="group" className="flex items-baseline gap-4 px-4 py-3">
            <span className="ui-text-13.5">Add search to the product list</span>
            <span className="font-mono ui-text-13 text-muted">pnpm test --filter web</span>
          </div>
        </Card>
      </Section>
      <section aria-labelledby={rowsId} className="flex flex-col gap-2.5" data-setting="session-rows">
        <h2 id={rowsId} className="m-0 px-0.5 ui-text-11.5 font-semibold uppercase tracking-[0.08em] text-muted">
          Session rows
        </h2>
        <div role="radiogroup" aria-labelledby={rowsId} className="flex gap-2.5">
          {ROW_STYLES.map((o, i) => (
            <button
              key={o.id}
              type="button"
              {...radioProps(i, ROW_STYLES.findIndex((x) => x.id === rows), ROW_STYLES.length, pickRows)}
              className={cx("flex min-w-0 flex-1 flex-col items-stretch gap-2.5 rounded-[10px] border px-4 py-3.5 text-left", rows === o.id ? "border-accent bg-selected" : "border-border bg-panel hover:bg-panel-2")}
            >
              <span className="flex flex-col gap-1">
                <span className="ui-text-13">{o.label}</span>
                <span className="ui-text-12 text-muted">{o.hint}</span>
              </span>
              <SessionRowsPreview style={o.id} />
            </button>
          ))}
        </div>
        <span className="px-0.5 ui-text-12 text-muted">How a session in the sidebar shows the task it works on. Right-click a session to link it to a task.</span>
      </section>
      <Section title="Editor and diffs">
        <Card>
          <Row setting="editor-theme" label="Colour theme of files and diffs" htmlFor="settings-theme" hint="Syntax colours in editor tabs and the Changes diff.">
            <select id="settings-theme" className={cx(fieldCls, "w-[200px]")} value={theme} onChange={(e) => updateSettings({ editorTheme: e.target.value })}>
              {EDITOR_THEMES.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.label}
                </option>
              ))}
            </select>
          </Row>
          <div className="px-4 py-3.5">
            <ThemeSample theme={theme} />
          </div>
        </Card>
      </Section>
    </>
  );
}

/** One of the two New shells cards. */
function ShellCard({ on, title, badge, children, radio }: { on: boolean; title: string; badge?: string; children: string; radio: ReturnType<typeof radioProps> }) {
  return (
    <button
      type="button"
      {...radio}
      className={cx("flex flex-1 flex-col items-start gap-1.5 rounded-[10px] border px-4 py-3.5 text-left", on ? "border-accent bg-selected" : "border-border bg-panel hover:bg-panel-2")}
    >
      <span className="flex items-center gap-2 ui-text-13">
        {title}
        {badge && <span className="ui-text-11.5 text-faint">{badge}</span>}
      </span>
      <span className="ui-text-12 text-muted">{children}</span>
    </button>
  );
}

export function TerminalPage() {
  const t = useStore((s) => s.settings.term);
  const setTerm = (patch: Partial<typeof t>) => updateSettings({ term: { ...t, ...patch } });
  const shells = useId();
  const pickShell = (i: number) => setTerm({ classicPrompt: i === 1 });
  return (
    <>
      <PageHeading title="Terminal">
        Shell and run terminals. The font size is under{" "}
        <button type="button" className="text-accent-2 hover:text-accent" onClick={() => go("appearance")}>
          Appearance
        </button>
        , as it scales the whole app.
      </PageHeading>
      <Section title="Font">
        <Card>
          <div data-setting="font-family" className="flex flex-col gap-2 px-4 py-3.5">
            <label htmlFor="settings-font-family" className="ui-text-13">
              Font family
            </label>
            <input id="settings-font-family" spellCheck={false} className={cx(fieldCls, "font-mono")} value={t.fontFamily} onChange={(e) => setTerm({ fontFamily: e.target.value })} />
            <span className="ui-text-12 text-muted">A CSS font list; the first one installed wins.</span>
          </div>
        </Card>
      </Section>
      <section aria-labelledby={shells} className="flex flex-col gap-2.5" data-setting="new-shells">
        <h2 id={shells} className="m-0 px-0.5 ui-text-11.5 font-semibold uppercase tracking-[0.08em] text-muted">
          New shells
        </h2>
        <div role="radiogroup" aria-labelledby={shells} className="flex gap-2.5">
          <ShellCard on={!t.classicPrompt} title="Blocks" badge="default" radio={radioProps(0, t.classicPrompt ? 1 : 0, 2, pickShell)}>
            The input editor at the bottom, each command shown as a block with its output, exit status and time.
          </ShellCard>
          <ShellCard on={t.classicPrompt} title="Classic" radio={radioProps(1, t.classicPrompt ? 1 : 0, 2, pickShell)}>
            The shell keeps its own prompt and you type into the terminal. No input editor.
          </ShellCard>
        </div>
        <span className="px-0.5 ui-text-12 text-muted">Applies to shells opened from now on. A running shell keeps its mode.</span>
      </section>
      <Section title="Keyboard and clipboard">
        <Card>
          <SwitchRow setting="option-meta" label="Use Option as Meta" hint="⌥B, ⌥F and friends move by word in shells and Emacs-style programs." on={t.optionIsMeta} onChange={(on) => setTerm({ optionIsMeta: on })} />
          <SwitchRow
            setting="osc52"
            label="Let programs write to the clipboard"
            hint="OSC 52, as used by tmux and Neovim over SSH. Any program in a terminal could then replace what you copied."
            on={t.allowOsc52}
            onChange={(on) => setTerm({ allowOsc52: on })}
          />
        </Card>
      </Section>
      <Section title="Rendering">
        <Card>
          <SwitchRow setting="webgl" label="GPU rendering" hint="Draws terminals with WebGL. Off, they draw with the slower DOM renderer." on={t.webgl} onChange={(on) => setTerm({ webgl: on })} />
        </Card>
      </Section>
    </>
  );
}

/** This Mac's Claude in Chrome switch (X103), kept by its daemon in
 * `claude.toml`; `null` while unread or when the daemon is too old. */
function ChromeRow() {
  const [settings, setSettings] = useState<ClaudeSettings | null>(null);
  useEffect(() => {
    void rpc<ClaudeSettings>("local", M.claudeSettings)
      .then(setSettings)
      .catch(() => setSettings(null));
  }, []);
  const set = (chrome: boolean) => {
    setSettings({ chrome });
    void rpc<ClaudeSettings>("local", M.claudeSetSettings, { chrome })
      .then(setSettings)
      .catch((e) => {
        errorToast(e);
        setSettings({ chrome: !chrome });
      });
  };
  return (
    <SwitchRow
      setting="claude-chrome"
      label="Claude in Chrome"
      hint="New Claude sessions on this Mac start with --chrome and can use the Claude in Chrome extension. Running ones get it when they next start."
      on={!!settings?.chrome}
      disabled={!settings}
      onChange={set}
    />
  );
}

/** The account's default model and effort for a new Claude session (X122):
 * the models Claude Code offers on this Mac, and the efforts of the chosen
 * one. Disabled on a daemon from before, which keeps none. */
function ModelAndEffortRows({ model, effort }: { model: string; effort: string }) {
  const known = useStore((s) => s.claudeDefaults !== null);
  const models = useClaudeModels("local", undefined);
  const menu = modelMenu(models);
  const offered = [...menu.latest, ...menu.more];
  // A default set on another Mac that this one does not list still shows.
  const choices = offered.some((m) => m.id === model) ? offered : [{ id: model, label: claudeModelLabel(models, model) }, ...offered];
  const efforts = agentEfforts("claude", models, model);
  // An effort this model lacks, set on another Mac: what a new session gets instead.
  const shownEffort = (models.length ? effortAfter(models, model, effort) : effort) ?? "";
  const pickModel = (id: string) => {
    const next = models.length ? effortAfter(models, id, effort) : effort;
    void setClaudeDefaults(next && next !== effort ? { model: id, effort: next } : { model: id });
  };
  return (
    <Card>
      <Row setting="default-model" label="Default model" htmlFor="default-model" hint="The model a new Claude session starts with.">
        <select id="default-model" className={cx(selectCls, "w-[220px] shrink-0")} disabled={!known} value={model} onChange={(e) => pickModel(e.target.value)}>
          {choices.map((m) => (
            <option key={m.id} value={m.id}>
              {m.label}
            </option>
          ))}
        </select>
      </Row>
      <Row setting="default-effort" label="Default effort" htmlFor="default-effort" hint={efforts.length ? "How hard Claude thinks. A model that lacks it starts at High." : "This model has no effort levels."}>
        <select id="default-effort" className={cx(selectCls, "w-[220px] shrink-0")} disabled={!known || !efforts.length} value={shownEffort} onChange={(e) => void setClaudeDefaults({ effort: e.target.value })}>
          {efforts.map((e) => (
            <option key={e.id} value={e.id}>
              {e.label}
            </option>
          ))}
        </select>
      </Row>
    </Card>
  );
}

export function AgentsPage() {
  const start = useStartWith();
  const mode = start.mode;
  const planMode = useStore((s) => resolvePlanMode(s.settings.planApproveMode));
  const toolCalls = useStore((s) => s.settings.toolCalls);
  const modeId = useId();
  const planId = useId();
  const toolsId = useId();
  return (
    <>
      <PageHeading title="Agents">How new Claude sessions start and how their conversation reads. A project's own agents are in its project settings.</PageHeading>
      <Section title="New Claude sessions" hint="The same on every Mac of your account and on the phone. Each new session can still pick its own.">
        <ModelAndEffortRows model={start.model} effort={start.effort} />
      </Section>
      <section aria-labelledby={modeId} className="flex flex-col gap-2.5" data-setting="default-mode">
        <div className="flex flex-col gap-1 px-0.5">
          <h2 id={modeId} className="m-0 ui-text-11.5 font-semibold uppercase tracking-[0.08em] text-muted">
            Default permission mode
          </h2>
          <span className="ui-text-12 text-muted">For new Claude sessions, on every Mac of your account and on the phone. ⇧Tab in a session cycles modes.</span>
        </div>
        <RadioList value={mode} options={CLAUDE_MODES} onChange={(v) => void setClaudeDefaults({ mode: v })} labelledBy={modeId} />
      </section>
      <Section title="Plans and conversation">
        <Card>
          <Row setting="plan-approve" label="When a plan is approved, switch to" labelId={planId} hint="The mode Claude works in after you approve its plan.">
            <Segmented value={planMode} options={PLAN_APPROVE_MODES} onChange={(v) => updateSettings({ planApproveMode: v })} labelledBy={planId} />
          </Row>
          <Row setting="tool-calls" label="Tool calls in the conversation" labelId={toolsId} hint="Collapsed folds a run of calls into one row; expanded shows one row per call.">
            <Segmented<ToolCallView>
              value={toolCalls}
              options={[
                { id: "collapsed", label: "Collapsed" },
                { id: "expanded", label: "Expanded" },
              ]}
              onChange={(v) => updateSettings({ toolCalls: v })}
              labelledBy={toolsId}
            />
          </Row>
        </Card>
      </Section>
      <Section title="Browser">
        <Card>
          <ChromeRow />
        </Card>
      </Section>
    </>
  );
}

const BANNER_LABELS = { blocked: "an agent needs you", done: "an agent is done", error: "an agent fails" } as const;

export function NotificationsPage() {
  const focused = useStore((s) => s.settings.notifyWhenFocused);
  const sounds = useStore((s) => s.settings.sounds);
  const banners = useStore((s) => s.settings.banners);
  const muted = useStore((s) => !!s.settings.muted);
  const syncBanner = useStore((s) => s.settings.syncBanner !== false);
  return (
    <>
      <PageHeading title="Notifications">How moonlet gets your attention when an agent finishes, fails or needs you.</PageHeading>
      <Section title="Desktop notifications">
        <Card>
          <SwitchRow
            setting="notify-focused"
            label="Notify even while moonlet is focused"
            hint="Off: a notification only when moonlet's window is in the background."
            on={focused}
            onChange={(on) => updateSettings({ notifyWhenFocused: on })}
          />
          {SOUND_EVENTS.map((ev) => (
            <SwitchRow
              key={ev.id}
              setting={`banner-${ev.id}`}
              label={`Notification when ${BANNER_LABELS[ev.id]}`}
              on={bannerOn(banners, ev.id)}
              onChange={(on) => updateSettings({ banners: { ...banners, [ev.id]: on } })}
            />
          ))}
          <SwitchRow
            setting="banner-sync"
            label="Notification when a file differs between machines"
            hint="A session kept in sync had the same file changed on its central host and on this Mac."
            on={syncBanner}
            onChange={(on) => updateSettings({ syncBanner: on })}
          />
        </Card>
      </Section>
      <Section title="Sounds" hint="Played when you are not watching the agent. macOS system sounds.">
        <Card>
          <SwitchRow setting="muted" label="Mute all sounds" hint="Also the bell in the sidebar footer." on={muted} onChange={(on) => updateSettings({ muted: on })} />
          {SOUND_EVENTS.map((ev) => {
            const current = soundFor(sounds, ev.id) ?? "";
            const id = `settings-sound-${ev.id}`;
            return (
              <div key={ev.id} data-setting={`sound-${ev.id}`} className="flex items-center gap-3 px-4 py-3">
                <StateGlyph state={ev.id} />
                <label htmlFor={id} className="flex-1 ui-text-13">
                  {ev.label}
                </label>
                <select id={id} className={cx(fieldCls, "w-[160px]")} value={current} onChange={(e) => updateSettings({ sounds: { ...DEFAULT_SOUNDS, ...sounds, [ev.id]: e.target.value } })}>
                  <option value="">Off</option>
                  {SYSTEM_SOUNDS.map((n) => (
                    <option key={n} value={n}>
                      {n}
                    </option>
                  ))}
                </select>
                <IconButton title={current ? `Play ${current}` : "Play"} disabled={!current} onClick={() => void hostsApi.playSound(current).catch(errorToast)}>
                  <Play size={12} />
                </IconButton>
              </div>
            );
          })}
        </Card>
      </Section>
    </>
  );
}
