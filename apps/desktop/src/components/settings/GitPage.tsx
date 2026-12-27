// Settings › Git (X55): branches, worktrees and archiving, per host. Each
// host's daemon keeps its own, in `~/.moonlet/git.toml`.

import { useEffect, useId, useRef, useState } from "react";
import { revealItemInDir } from "@tauri-apps/plugin-opener";
import { Folder, GitBranch } from "lucide-react";
import { onDaemonEvent, rpc } from "../../lib/daemon";
import { ARCHIVE_BRANCHES, archiveHint, branchPreview, fetchOptions, gitHeading, gitHosts, gitSettingsOf, gitShown, hasOtherMacs, prefixError, setThereText, tooOldText, worktreesFolder, worktreesText } from "../../lib/gitSettings";
import { EV, M, type DaemonInfo, type GitSettings, type WorkerSettingsEntry } from "../../lib/protocol";
import { errorToast, setGitSettings, useStore } from "../../lib/store";
import { Button, cx, selectCls } from "../ui";
import { Card, PageHeading, Row, Section, Segmented, SwitchRow, fieldCls, radioProps } from "./controls";

function HostSwitch({ host, onChange }: { host: string; onChange: (host: string) => void }) {
  const hosts = useStore((s) => s.hosts);
  const options = gitHosts(hosts);
  const id = useId();
  if (options.length < 2) return null;
  return (
    <>
      <span id={id} className="sr-only">
        Host
      </span>
      <Segmented value={options.some((o) => o.id === host) ? host : "local"} options={options} onChange={onChange} labelledBy={id} />
    </>
  );
}

const mono = (text: string) => <span className="font-mono">{text}</span>;

/** "Branch prefix": saved when the field is left or the page closes, if
 * git would take it. */
function PrefixRow({ value, disabled, setThere, onSave }: { value: string; disabled: boolean; setThere: string | null; onSave: (prefix: string) => void }) {
  const [text, setText] = useState(value);
  useEffect(() => setText(value), [value]);
  const error = prefixError(text);
  const save = () => {
    if (!error && text !== value) onSave(text);
  };
  // Closing Settings unmounts the field without a blur.
  const latest = useRef(save);
  latest.current = save;
  useEffect(() => () => latest.current(), []);
  return (
    <div data-setting="git-branch-prefix" className="grid grid-cols-[220px_minmax(0,1fr)] items-start gap-4 px-4 py-3.5">
      <div className="flex flex-col gap-[3px] pt-[5px]">
        <label htmlFor="git-prefix" className="ui-text-13">
          Branch prefix
        </label>
        <span className="ui-text-12 text-muted">Put before the name of every new session's branch. Empty for none.</span>
      </div>
      <div className="flex min-w-0 flex-col gap-1.5">
        <input
          id="git-prefix"
          className={cx(fieldCls, "font-mono ui-text-12.5")}
          spellCheck={false}
          disabled={disabled}
          value={text}
          aria-invalid={!!error}
          aria-describedby="git-prefix-preview"
          onChange={(e) => setText(e.target.value)}
          onBlur={save}
          onKeyDown={(e) => e.key === "Enter" && save()}
        />
        <span id="git-prefix-preview" className="flex min-w-0 items-center gap-1.5 font-mono ui-text-12 text-faint">
          <GitBranch size={12} className="shrink-0" />
          <span className="truncate">
            <span className="text-accent-2">{text}</span>
            {branchPreview("")}
          </span>
        </span>
        {error && <span className="ui-text-11.5 text-error">{error}</span>}
        <span className="ui-text-11.5 text-faint">
          {setThere ?? (
            <>
              Try {mono("marcin/")}, {mono("feat/")} or nothing. A project's {mono("branch_prefix")} wins over this.
            </>
          )}
        </span>
      </div>
    </div>
  );
}

const STARTS: { id: GitSettings["start_from"]; title: React.ReactNode; text: React.ReactNode }[] = [
  {
    id: "local",
    title: (
      <span className="flex items-center gap-2">
        <span className="font-mono ui-text-12.5 font-medium">main</span>
        <span className="ui-text-11.5 text-faint">default</span>
      </span>
    ),
    text: "The local branch as it is. Fast, works offline; may miss work merged since the last pull.",
  },
  {
    id: "origin",
    title: <span className="font-mono ui-text-12.5 font-medium">origin/main</span>,
    text: <>Fetches first, so every session starts from the latest merged work. Falls back to {mono("main")} when offline.</>,
  },
];

function StartRow({ value, disabled, onChange }: { value: GitSettings["start_from"]; disabled: boolean; onChange: (v: GitSettings["start_from"]) => void }) {
  const id = useId();
  const checked = STARTS.findIndex((x) => x.id === value);
  return (
    <div data-setting="git-start-from" className="flex flex-col gap-2.5 px-4 py-3.5">
      <div className="flex flex-col gap-[3px]">
        <span id={id} className="ui-text-13">
          Start new branches from
        </span>
        <span className="ui-text-12 text-muted">The project's base branch, {mono("main")} unless its settings say otherwise.</span>
      </div>
      <div role="radiogroup" aria-labelledby={id} className="grid grid-cols-2 gap-2">
        {STARTS.map((o, i) => (
          <button
            key={o.id}
            type="button"
            disabled={disabled}
            {...radioProps(i, checked, STARTS.length, (k) => onChange(STARTS[k].id))}
            className={cx("flex flex-col items-start gap-1.5 rounded-lg border px-3.5 py-3 text-left disabled:opacity-40", o.id === value ? "border-accent bg-selected" : "border-border bg-panel-2 hover:bg-hover")}
          >
            {o.title}
            <span className="ui-text-12 leading-[1.45] text-muted">{o.text}</span>
          </button>
        ))}
      </div>
    </div>
  );
}

/** Where the host's daemon puts worktrees; Reveal in Finder on This Mac. */
function WorktreesRow({ host }: { host: string }) {
  const [info, setInfo] = useState<DaemonInfo | null>(null);
  useEffect(() => {
    setInfo(null);
    void rpc<DaemonInfo>(host, M.daemonInfo).then(setInfo, () => {});
  }, [host]);
  const folder = info && worktreesFolder(info);
  return (
    <div data-setting="git-worktrees" className="flex items-center gap-6 px-4 py-3.5">
      <div className="flex min-w-0 flex-1 flex-col gap-[3px]">
        <span className="ui-text-13">Worktrees folder</span>
        <span className="truncate font-mono ui-text-12 text-muted">{info && folder ? worktreesText(folder, info.home) : "…"}</span>
      </div>
      {host === "local" && folder && (
        <Button variant="ghost" size="sm" onClick={() => void revealItemInDir(folder).catch(errorToast)}>
          <Folder size={12} /> Reveal in Finder
        </Button>
      )}
    </div>
  );
}

const WORKTREE = [
  { id: "remove", label: "Remove" },
  { id: "keep", label: "Keep" },
] as const;

/** Whether `host`'s account has other Macs, read again as one joins. */
function useOtherMacs(host: string): boolean {
  const account = useStore((s) => s.accounts[host]);
  const [members, setMembers] = useState<WorkerSettingsEntry[] | null>(null);
  useEffect(() => {
    // Answers from a host switched away from are dropped.
    let live = true;
    setMembers(null);
    const read = () =>
      void rpc<WorkerSettingsEntry[]>(host, M.workerSettings).then(
        (m) => live && setMembers(m),
        () => {},
      );
    read();
    const off = onDaemonEvent((e) => {
      if (e.host === host && e.name === EV.workerSettingsChanged) read();
    });
    return () => {
      live = false;
      void off.then((f) => f());
    };
  }, [host]);
  return hasOtherMacs(account, members);
}

export function GitPage() {
  const [picked, setPicked] = useState("local");
  const connected = useStore((s) => gitHosts(s.hosts).some((o) => o.id === picked));
  const host = connected ? picked : "local";
  const stored = useStore((s) => s.gitSettings[host]);
  const label = useStore((s) => (host === "local" ? "This Mac" : (s.hosts[host]?.label ?? host)));
  const account = useStore((s) => s.accounts[host]);
  const g = gitSettingsOf({ [host]: stored }, host);
  // On a member, an archive field asked of the central host waits for it (X127).
  const shown = gitShown(g, account?.central ?? null);
  const a = shown.values;
  const tooOld = stored === null;
  const thereText = useStore((s) => setThereText(s.hosts[host]));
  const setThere = tooOld ? null : thereText;
  const otherMacs = useOtherMacs(host) && !tooOld;
  // The account's fields: the branch prefix and the archive settings.
  const locked = tooOld || !!setThere;
  const set = (patch: Parameters<typeof setGitSettings>[1]) => void setGitSettings(host, patch);
  const fetchId = useId();
  const worktreeId = useId();
  return (
    <>
      <PageHeading title="Git" aside={<HostSwitch host={host} onChange={setPicked} />}>
        {gitHeading(otherMacs)}
      </PageHeading>
      {tooOld && <p className="m-0 rounded-md border border-[#4a3b17] bg-[#2a2210] px-3 py-2 ui-text-12.5 text-blocked">{tooOldText(label)}</p>}
      <Section title="New sessions">
        <Card>
          <PrefixRow value={g.branch_prefix} disabled={locked} setThere={setThere} onSave={(branch_prefix) => set({ branch_prefix })} />
          <StartRow value={g.start_from} disabled={tooOld} onChange={(start_from) => set({ start_from })} />
          <WorktreesRow host={host} />
        </Card>
      </Section>
      <Section title="Archiving a session" hint={archiveHint(host, setThere, otherMacs)}>
        <Card>
          <Row setting="git-archive-worktree" label="Worktree folder" labelId={worktreeId} hint={shown.waiting("archive_worktree") ?? "Kept folders stay on disk; unarchiving reuses them."}>
            <Segmented value={a.archive_worktree} options={WORKTREE} onChange={(v) => set({ archive_worktree: v })} labelledBy={worktreeId} disabled={locked} />
          </Row>
          <Row setting="git-archive-branch" label="Local branch" htmlFor="git-archive-branch" hint={shown.waiting("archive_branch") ?? ARCHIVE_BRANCHES.find((b) => b.id === a.archive_branch)?.hint}>
            <select id="git-archive-branch" className={cx(selectCls, "w-[220px] shrink-0 disabled:opacity-40")} disabled={locked} value={a.archive_branch} onChange={(e) => set({ archive_branch: e.target.value as GitSettings["archive_branch"] })}>
              {ARCHIVE_BRANCHES.map((b) => (
                <option key={b.id} value={b.id}>
                  {b.label}
                </option>
              ))}
            </select>
          </Row>
          <SwitchRow
            setting="git-delete-remote"
            label="Also delete the branch on origin"
            hint={shown.waiting("delete_remote_branch") ?? "Only when its PR merged. Skip if GitHub already deletes head branches for the repository."}
            on={a.delete_remote_branch}
            disabled={locked}
            onChange={(on) => set({ delete_remote_branch: on })}
          />
          <SwitchRow
            setting="git-warn-unpushed"
            label="Warn before losing unpushed work"
            hint={shown.waiting("warn_unpushed") ?? "Lists uncommitted files and commits not on origin before the folder or branch goes."}
            on={a.warn_unpushed}
            disabled={locked}
            onChange={(on) => set({ warn_unpushed: on })}
          />
          <SwitchRow
            setting="git-archive-on-merge"
            label="Archive when its pull request merges"
            hint={shown.waiting("archive_on_merge") ?? "Archives a session, as Archive does, once its pull request merges. Sessions with uncommitted files or commits not on origin are left alone."}
            on={a.archive_on_merge}
            disabled={locked}
            onChange={(on) => set({ archive_on_merge: on })}
          />
          <div className="pl-6">
            <SwitchRow
              setting="git-archive-on-close"
              label="Also when its pull request is closed without merging"
              hint={shown.waiting("archive_on_close") ?? "A closed pull request can be reopened. Its branch and commits stay unless the settings above delete them."}
              on={a.archive_on_close}
              disabled={locked || !a.archive_on_merge}
              onChange={(on) => set({ archive_on_close: on })}
            />
          </div>
        </Card>
      </Section>
      <Section title="Commits and pull requests">
        <Card>
          <SwitchRow setting="git-stage-all" label="Stage all changes before committing" hint="The Commit dialog's checkbox starts this way." on={g.stage_all} disabled={tooOld} onChange={(on) => set({ stage_all: on })} />
          <SwitchRow setting="git-draft-prs" label="Open pull requests as drafts" hint="Create pull request's Draft checkbox starts this way." on={g.draft_prs} disabled={tooOld} onChange={(on) => set({ draft_prs: on })} />
        </Card>
      </Section>
      <Section title="Pull requests">
        <Card>
          <SwitchRow
            setting="git-auto-fix"
            label="Auto-fix pull requests"
            hint="Claude fixes failing checks and answers review comments on your pull requests opened from now on. It pushes and may post as you."
            on={g.auto_fix_prs}
            disabled={tooOld}
            onChange={(on) => set({ auto_fix_prs: on })}
          />
        </Card>
      </Section>
      <Section title="Keeping base branches current">
        <Card>
          <Row setting="git-fetch" label="Fetch from origin" labelId={fetchId} hint="For the ↓ chip next to a project. Also after a session's PR merges.">
            <Segmented value={String(g.fetch_minutes)} options={fetchOptions(g.fetch_minutes)} onChange={(v) => !tooOld && set({ fetch_minutes: Number(v) })} labelledBy={fetchId} />
          </Row>
          <SwitchRow
            setting="git-fast-forward"
            label="Fast-forward base branches automatically"
            hint={<>When {mono("main")} is only behind origin, pull it without a click. A diverged branch still waits for you.</>}
            on={g.fast_forward_base}
            disabled={tooOld}
            onChange={(on) => set({ fast_forward_base: on })}
          />
        </Card>
      </Section>
    </>
  );
}
