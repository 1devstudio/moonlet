# X143 — Reconnect and disconnect a session's MCP servers

- **Status:** implemented
- **Priority / phase:** P1 · phase 4
- **Related:** [X29](X29-chat-plus-menu-and-mcp.md) (the `+` menu's MCP servers), [X33](X33-workspace-claude-profiles.md) (Claude profiles)
- **References:** user request of 2026-12-11. Signing a profile in to another account lost the MCP connections of the sessions already running; the user wants to reconnect, and to disconnect a server, in a running session. They also asked to check that the menu always shows every server.

## Summary

A running Claude agent reads its claude.ai connectors once, for the account it started with. After the profile signs in to another account, those connectors stop working, and before this change the menu offered only **Retry** on a failed server. Claude Code 2.1.345 has two control requests for this: `reload_connectors` reads the signed-in account's connectors again, and `mcp_toggle` turns one server off or on in the running agent. The MCP list gets **Reconnect all**, and each server's card gets **Reconnect**, **Disconnect** and **Connect**. When the app's Sign in… window finishes a sign-in, every Claude agent running in that profile reconnects its connectors by itself. Codex sends its servers a page at a time, and moonlet now reads every page, so the list is never cut short.

## User journey

1. The workspace "Acme" runs on the Work profile. A session's agent is running, with `claude.ai Linear` and `claude.ai Slack` connected.
2. The user opens Settings › Claude Code › Profiles and signs Work in to another account. The Sign in… window closes when `claude auth login` succeeds.
3. The session's agent reconnects its claude.ai connectors at once: the `+` menu lists the new account's connectors, with no restart.
4. Later, the user opens `+` › `MCP servers`, hovers `claude.ai Slack` and clicks **Disconnect**. The card says `Disabled` and offers **Connect**. The header reads `MCP servers · 1/3`.
5. The user clicks **Connect**. The server reconnects, and the card lists its tools again.
6. The user clicks **Reconnect all** (the ↻ in the list's header). The agent reads its account's connectors again and retries each failed server.

## Behaviour and acceptance criteria

- [x] `chat.mcp` takes three more actions. `reload` sends Claude `reload_connectors`, plus `mcp_reconnect` for each failed server that is not a claude.ai connector. `disconnect` sends `mcp_toggle {serverName, enabled: false}`, and `connect` sends it with `enabled: true`. After each reply, success or error, moonlet asks for `mcp_status`, which shows the result. A session that loads no claude.ai connectors refuses the reload ("This session does not load claude.ai connectors."), and the status is still read. (`claude.rs`: `disconnecting_turns_a_server_off_and_connecting_turns_it_on`, `reconnecting_all_reloads_the_connectors_and_retries_failed_servers`, with replies captured from Claude Code 2.1.345)
- [x] A disconnected server stays in the list as `disabled`, because Claude Code's `mcp_status` keeps it there. Disconnect lasts only as long as the running agent: nothing in the Claude config changes, and the server comes back when the agent restarts. (user decision, 2026-12-11)
- [x] `profile.status` takes `after_sign_in: true`. When it is set and the profile is signed in, every Claude agent running in that profile's folder reconnects its connectors, as `reload` does. Agents in other profiles, and agents that are not running, are left alone: an agent that is not running loads the connectors when it next starts. A `profile.status` without the flag reconnects nothing. (`session.rs`: `signing_a_profile_in_reconnects_its_running_agents_connectors`; `daemon.rs`: `a_finished_sign_in_reconnects_the_running_agents_connectors`)
- [x] The Sign in… window sends `after_sign_in` when `claude auth login`, with either billing, exits 0. A failed sign-in and a sign-out do not send it. (`profiles.test.ts`: `signedIn`)
- [x] Codex's `mcpServerStatus/list` gives the servers a page at a time (`nextCursor`). moonlet asks for each following page with `cursor`, and shows the list once the last page is in. For Codex, `reload` lists the servers again. Codex has no switch for a single server, so `disconnect` and `connect` do nothing there. (`codex.rs`: `every_page_of_mcp_servers_is_listed`)
- [x] What a server's card offers: a connected Claude server, **Reconnect** and **Disconnect**; a disabled one, **Connect**; a server that is starting, has failed or needs sign-in, **Disconnect** (a failed server keeps **Retry**, and one that needs sign-in keeps **Authenticate**); a server that is signing in, nothing more. Codex servers get none of these buttons. (`plusMenu.test.ts`: `mcpButtons`)
- [x] The list's header has **Reconnect all**, for Claude and Codex chats. (`plus-menu.e2e.ts`)
- [x] The menu shows every server the agent reports. Claude's `mcp_status` lists every server, including disabled ones and ones that need sign-in; moonlet drops only a row without a name, and the menu neither caps nor filters the list (it scrolls). Codex was the gap, fixed above. (checked 2026-12-11 against a real profile with 13 claude.ai connectors; `claude.rs` `refreshing_mcp_servers_asks_for_their_status`)

## UI

    ┌ MCP servers · 2/3        ↻ ┐┌ ● claude.ai Slack                Connected ┐
    │ ● claude.ai Slack        › ││ Transport  claude.ai                       │
    │ ● linear                 › ││ Endpoint   https://mcp.slack.com/mcp       │
    │ ● broken                 › ││ Scope      claudeai                        │
    └────────────────────────────┘│ [Reconnect]  Disconnect                    │
                                  │ 2 tools                                    │
                                  └────────────────────────────────────────────┘

↻ is **Reconnect all** (tooltip). **Reconnect** and **Connect** are subtle buttons; **Disconnect** is a ghost button.

## Protocol and RPCs

- `chat.mcp { id, action, server? }`: `action` may also be `reload`, `disconnect` or `connect`.
- `profile.status { id?, after_sign_in? }`. Older daemons ignore the new field.
- Claude control requests: `reload_connectors {}` and `mcp_toggle { serverName, enabled }`, both checked by hand on Claude Code 2.1.345.
- Codex: `mcpServerStatus/list { threadId, detail, cursor? }` → `{ data, nextCursor }` (codex `app-server-protocol` schema `ListMcpServerStatusParams`/`ListMcpServerStatusResponse`).

## Data and config

Nothing is saved: Disconnect lives in the running agent only.

## Security considerations

- `reload_connectors` is documented by Claude Code as "only for the program that started this process, after something a person did". The app sends it only on a click (**Reconnect all**) or after the user signed in through its Sign in… window. The daemon does not check where an `after_sign_in` comes from: like the rest of `profile.status` and `chat.mcp`, it relies on the socket being private to the user (S1). The flag only reloads connectors of agents already running in a signed-in profile; it changes no configuration and signs nothing in.
- `chat.mcp` and `profile.status` keep the callers they had (X29, X33); the new actions change only the running agent's own servers.

## Out of scope

- Disconnecting a server for good, or for every session: that is Claude's own configuration (`claude mcp`, or claude.ai's connector settings).
- Disconnecting a Codex server.
- Reconnecting after a sign-in made outside moonlet, such as `claude auth login` typed in a terminal: **Reconnect all** covers it.

## Test plan

- Rust: `claude.rs` and `codex.rs` adapter tests with captured replies; `session.rs` with a fake `claude` in two profiles; `daemon.rs` over RPC with a fake `claude` that is signed in.
- Vitest: `plusMenu.test.ts` (`mcpButtons`), `profiles.test.ts` (`signedIn`).
- E2E: `plus-menu.e2e.ts` disconnects and connects a server, and Reconnect all lists a new connector.

## Open questions

- None yet. Checked by hand, not in tests: `reload_connectors` on a real account (2026-12-11) answered success and listed the account's connectors again.
