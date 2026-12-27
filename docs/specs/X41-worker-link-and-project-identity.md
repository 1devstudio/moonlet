# X41 — Worker link and project identity

- **Status:** implemented (untried between two real Macs)
- **Priority / phase:** P1 · phase 4 (new scope: sessions across machines)
- **PRD refs:** none (new scope)
- **Related ADRs:** [0009](../adr/0009-central-host-workers-live-copies.md), [0011](../adr/0011-machines-connect-over-the-tailnet.md) (the tailnet transport), [0008](../adr/0008-phone-link-over-tailscale.md) (`moonlet-link`)
- **Depends on:** [X57](X57-tailnet-hosts.md), ADR 0011's pairing slice (a desktop pairs with a remote host over the tailnet, and `moonlet-link` gets the tailnet connector).

## Summary

The first slice of [ADR 0009](../adr/0009-central-host-workers-live-copies.md).

- **The link:** a Mac can be linked to a **central host** as a **worker**. Its own `moonletd` dials out to the central host's tailnet listener ([ADR 0011](../adr/0011-machines-connect-over-the-tailnet.md)), authenticates with the token this Mac got when it paired with the host, and registers itself.
- **The worker list:** the central host keeps a list of linked workers. It notices within about 30 s when one goes away, for example when the lid closes.
- **Project identity:** every project gets one, its normalized origin plus its root commit. The central host can then tell which worker has which repository, whatever the path.

Nothing is routed or synced yet. Everything that only routing uses waits for the routing slice: slots, tool detection, live project updates and a Workers screen.

## User journey

1. On the MacBook, Settings › Hosts already lists `studio-mini`, added and paired over the tailnet (ADR 0011). You choose **Make central host** on its row.
2. Settings › Machines › Hosts › This Mac has **Use this Mac for heavy commands**. You turn it on.
3. The line under the toggle reads "Linked to studio-mini since 10:42". If studio-mini runs a moonlet that speaks another protocol version, it reads "Update moonlet on studio-mini". If studio-mini has removed this Mac, it reads "studio-mini no longer accepts this Mac. Pair it again."
4. On the Mac mini, `moonlet rpc worker.list` shows "Alex's MacBook Pro", macOS arm64, 10 cores, its projects and its round trip.
5. You close the lid. Within about 30 s the worker is gone from the Mac mini's list. You open the lid, and it is back without you doing anything.

## Behaviour and acceptance criteria

### Link settings

- [x] `link.set {central, worker: {enabled, name}}` stores the link settings in `$MOONLET_HOME/link.json`, written with mode 0600. `link.get` returns them together with the link's state, without the token. (`the_file_is_private_and_the_shown_settings_have_no_token`, `a_linked_worker_is_listed_on_the_central_host_with_its_projects`)
- [x] `central` is `null` or `{name, addrs, token}`:
  - `name` is the host's label, such as `studio-mini`;
  - `addrs` are one or more `ip:port` addresses of the host's tailnet listener;
  - `token` is the device token this Mac got when it paired with the host.

  When the user chooses **Make central host**, the app's Rust side fills these in from its own entry for the host and calls `link.set` itself, so the token never reaches the webview (X57). The link then trades that token for a worker link of its own (see [The link's own credential](#the-links-own-credential)); the app keeps its token. (`choosing_a_central_host_hands_its_name_addresses_and_token_to_link_set`, `a_link_set_with_the_apps_own_token_leaves_the_app_its_token`, `worker-link.e2e.ts`)
- [x] The first time the daemon reads `link.json`, it gives this machine a **worker id**. The id is a random UUID that never changes afterwards and that `link.set` cannot edit. Workers are told apart by id, never by name. (`the_first_load_makes_a_worker_id_that_later_loads_keep`, `link_set_cannot_change_the_worker_id`, `a_worker_id_links_once_and_names_may_repeat`) A `link.json` that cannot be parsed (not JSON, not text) is moved aside to `link.json.bad` rather than written over, and this machine starts afresh with a new id. One that exists but cannot be opened is left as it is and not written at start. (`a_link_json_that_is_not_text_is_kept_aside_too`, `a_link_json_that_cannot_be_opened_is_never_written_over`) A `link.set` whose settings cannot be written fails, and the settings stay as they were. (`a_link_json_that_cannot_be_read_is_kept_aside_not_written_over`, `link_set_fails_and_keeps_the_settings_when_link_json_cannot_be_written`)
- [x] `name` is a label. It defaults to the Mac's computer name (the hostname on Linux) and `link.set` can change it. (`the_name_defaults_to_the_computer_name_and_link_set_changes_it`)
- [x] An invalid `central` is rejected with an error, and nothing is stored: an empty `name` or one with control characters, no `addrs` or one that is not `ip:port`, or a `token` that is not 64 hex characters. (`an_invalid_central_is_refused_and_nothing_is_stored`)
- [x] The link is open exactly when `central` is set and something needs it: **Use this Mac for heavy commands** (`enabled`), a session kept in sync, or a project that keeps its new sessions in sync ([X60](X60-keep-in-sync.md)). Since [X68](X68-account-state.md), the account this machine shares needs it too, so the link is open whenever `central` is set. Otherwise no link is opened, and an open link is closed within 1 s. Clearing `central`, or setting another host, while sessions are kept in sync with the current one never removes their copies: the app asks to stop them first, and copies left meanwhile wait, paused, for their own central host (X60). (`the_link_is_open_while_a_central_host_is_set_and_something_needs_it`, `turning_the_link_off_drops_the_worker_at_once_and_a_restarted_central_host_gets_it_back`)
- [x] The central host never links to itself. When one of `central.addrs` is one of this machine's own Tailscale addresses, `link.set` is rejected with "this Mac is the central host". Later slices count the central host as a worker directly. (`the_central_host_never_links_to_itself`, `a_mac_cannot_link_to_itself`)
- [x] Only the Mac's app sets or retries the link, as only it manages phone access (X39). `link.set` and `link.retry` from a paired device over the tailnet, from a phone routed through the Mac, or from the `moonlet` CLI are refused with `forbidden`. A paired device or an agent could otherwise point this Mac's link at a host of its choosing, which X60 would then let write into copies. [X61](X61-remote-hosts-for-heavy-commands.md) since lets a paired Mac change `worker` and pair the link, as it can already run commands on this machine; a phone and the CLI are still refused. (`a_paired_mac_cannot_set_the_central_host_directly`, `a_paired_mac_sets_the_link_and_a_phone_or_the_cli_cannot`, `a_phone_reaches_an_ssh_host_through_the_mac`)

### The link

- [x] The link is a `moonlet-link` `Host` with the tailnet `Connector` from ADR 0011's pairing slice. It tries `central.addrs` in order, 5 s each, and sends `auth {token}` as its first frame. The link is its own TCP connection, separate from the app's. (`a_linked_worker_is_listed_on_the_central_host_with_its_projects`)
- [x] After `authed`, the worker sends `Hello {client: "moonletd-worker"}` and then `worker.register`. The central host accepts that client name on a tailnet connection: `mobile.*` other than `mobile.hosts` and `mobile.unpair` is refused. The worker never calls `mobile.unpair`. What the connection may do beyond that is decided by the token it authenticated with, never by the client name (next section). (`the_central_hosts_requests_start_at_id_1_and_a_worker_manages_no_devices`)

### The link's own credential

Added 2026-11-17, after a security audit: the link used to authenticate with the token this Mac paired with, the same kind of token a paired Mac's app holds, so anything on the Mac that could read `link.json` could act as the app on the central host. The client name a connection sends in `hello` told the two apart, and a caller chooses that name itself.

- [x] The central host keeps a **worker link** as a `desktop` device with a mark, `worker_link`, in `mobile.json`, not as a new device kind: the methods members already use check for a paired Mac (`desktop`), a central host or app that predates the mark still reads the device, and the pairing code a Mac pairs with stays a `desktop` code. A connection that authenticates with a worker link's token is marked so when it authenticates, as a cloud machine's is (X63), and keeps that mark for its whole life. (`a_worker_link_replaces_the_macs_token_the_first_time_it_is_used`)
- [x] A worker link's connection reaches only the methods a member's daemon sends its central host, an allowlist (`WORKER_LINK_METHODS` in `daemon.rs`):
  - the link: `daemon.info`, `worker.register`, `account.sync`, and `worker.sleep` (X73: going to sleep, and awake again);
  - keeping projects in sync and routing copies (X60, X89): `session.list`, `project.list`, `sync.open`, `sync.fetch`, `sync.offer`, `sync.close`, `sync.closing`, `sync.update`;
  - the member's sessions and their files (X72, X74): `session.open`, `session.offer`, `session.chat`, `session.chat_pack`, `session.transcript`, `session.checkpoint`, `session.event`, `session.take`, `session.give_back`, `session.transcript_fetch`, `session.chat_fetch`, `session.yield`, `session.pin`, `session.files`, `session.files_fetch`, `files.checkout`;
  - design copies (X71): `design.offer`, `design.fetch`;
  - where the user is, URLs and sign-ins between members (X75): `presence.active`, `browser.route`, `tunnel.open`, `signins.here`;
  - heavy commands between members (X89): `peer.call`, `worker.status`, `worker.peers`, `cloud.overflow`, `exec.prepare`, `exec.start`, `exec.cancel`, `exec.done`.

  Anything else is refused with `forbidden`, whatever client name the connection says, so a method added later is refused to links until it is added to the list. So are `terminal.attach`, input to a terminal, `daemon.update` in place of `hello` (X69) and a `route` to an SSH host (X39), and the connection hears the events a worker hears. (`a_members_link_credential_is_refused_the_apps_methods_whatever_it_says_it_is`, and every test of `tests/account.rs`, `tests/mesh.rs`, `tests/sync.rs`, `tests/central_copies.rs`, `tests/exec.rs` and `tests/browser.rs` that links a member, which now goes through a worker link)
- [x] A paired Mac's app keeps everything it had, through its own token from pairing (X57), which is never a worker link. (`a_link_set_with_the_apps_own_token_leaves_the_app_its_token`)
- [x] A link that authenticated with a token this Mac paired with asks for a worker link before it registers: `worker.credential {replace}` over that connection. The central host makes a worker link under the Mac's name and returns its token. The member saves it in `link.json` with `"worker_link": true`, closes the link and links again with it. Only a connection authenticated with a paired Mac's own token may ask, never a phone, a cloud machine or a worker link. Asking again removes the worker links asked for before. A worker link the central host cannot save in `mobile.json` is never given, so a restart never strands the member. (`a_worker_link_that_cannot_be_saved_is_never_given`, `a_link_made_with_a_paired_macs_token_moves_to_a_worker_credential_by_itself`, `only_a_paired_macs_own_token_gets_a_worker_link`, `asking_again_drops_the_worker_link_asked_for_before`)
- [x] `replace` is true unless this Mac's app holds the same token in its host list (`app-hosts.json`, X57), as after **Make central host**. Since 2026-11-19 the app keeps the token in the Keychain and the file only its SHA-256 (`token_sha256`), which the daemon compares instead (`a_link_set_with_the_apps_token_kept_in_the_keychain_leaves_the_app_its_token`). With `replace`, the first time the worker link authenticates, the central host removes the paired token's device and closes its connections, so the old token stops working at all. Until then it still works: a member that could not save the new token links again with the old one and asks again. Without `replace`, the app's token stays the app's. A host list that is there but cannot be read may hold the token, so the link then keeps the paired token and does not ask. (`a_worker_link_replaces_the_macs_token_the_first_time_it_is_used`, `a_worker_link_beside_the_apps_token_leaves_that_token_working`, `a_link_made_with_a_paired_macs_token_moves_to_a_worker_credential_by_itself`, `a_link_set_with_the_apps_own_token_leaves_the_app_its_token`, `a_link_keeps_its_token_while_the_apps_host_list_cannot_be_read`)
- [x] Removing a paired Mac on the central host (revoked there, or unpaired by itself) removes the worker links it asked for too, so one Remove still cuts both the app and the link. (`removing_a_mac_removes_the_worker_link_it_asked_for`)
- [x] The worker ids and sign-ins a Mac's pairing had pass to its worker link: the link registers with the worker ids the Mac's token registered, and no other paired device takes them while the link moves, even once the old token is gone; the app on that Mac follows its member's sign-ins (X75). (`a_worker_id_stays_the_members_while_its_link_moves`, `a_link_made_with_a_paired_macs_token_moves_to_a_worker_credential_by_itself`, `a_link_set_with_the_apps_own_token_leaves_the_app_its_token`, `another_member_s_sign_in_is_answered_in_the_app_of_the_mac_that_pressed_sign_in`)
- [x] Existing links move by themselves, and no host is locked out by updating one side first:
  - a member that updates before its central host asks, gets `unknown_method`, and keeps linking with its paired token, as before; it moves the first time it links once the central host has updated (`a_member_keeps_its_paired_token_with_a_central_host_from_before_worker_links`);
  - a member that has not updated keeps linking with its paired token, which keeps what it has until the member updates (`the_central_hosts_requests_start_at_id_1_and_a_worker_manages_no_devices`, which links by hand as such a member);
  - a `link.set` or `link.pair` that sets a new central host or token makes the link ask again (`turning_the_link_off_drops_the_worker_at_once_and_a_restarted_central_host_gets_it_back`);
  - a central host moved back to a build from before this change reads a worker link as a plain paired Mac, with the powers such a build gave it.

- [x] A central host whose `authed` reply reports another protocol (the pairing slice adds `protocol` and `daemon_version` to it) puts the link in state `needs_update {daemon_version}`. An `unauthorized` reply to `auth` puts it in state `refused`, which the app words "studio-mini no longer accepts this Mac". In both states the link does not retry until `link.set` or `link.retry` is called; any `link.set` retries it. `link.retry` leaves a link that is connected or connecting alone. (`a_retry_leaves_a_working_link_alone`, `a_central_host_on_another_protocol_needs_an_update_and_waits_for_a_retry`, `a_mac_the_central_host_removed_says_so_and_waits_for_a_retry`)
- [x] A dropped link reconnects with `moonlet-link`'s backoff: 300 ms, doubling, capped at 5 s, as for the apps' host links. (`retries_wait_longer_each_time_up_to_five_seconds`, `turning_the_link_off_drops_the_worker_at_once_and_a_restarted_central_host_gets_it_back`)
- [x] The link's state is `off`, or one of `moonlet-link`'s host statuses: `connecting`, `connected {since}`, `reconnecting`, `needs_update {daemon_version}`, `refused` or `error {message}`. `link.get` reports it, and the event `link.changed` fires on every change, once for each `link.set`. (`a_linked_worker_is_listed_on_the_central_host_with_its_projects`, `one_link_set_says_link_changed_once`, `a_central_host_on_another_protocol_needs_an_update_and_waits_for_a_retry`)
- [x] A link whose paired token is still to be traded for a worker link stays `connecting` once connected with it, until the trade is done and the worker link's own connection is up; then it is `connected`, once. A central host that gives no worker link (from before X41), or a host list the link cannot read, leaves the first connection the link's: `connected` as soon as the link gives up the trade, before it registers (`a_member_keeps_its_paired_token_with_a_central_host_from_before_worker_links` and `a_link_keeps_its_token_while_the_apps_host_list_cannot_be_read` reach this, checking the registration). Until 2026-11-19 every first link went `connected`, `connecting`, `error` ("studio-mini is not connected", a registration sent on the closed connection) and `connected` again, which apps and tests both saw. (`link.rs` a_first_link_says_connecting_until_its_worker_link_is_made_then_connected_once)
- [x] A worker linking with the same worker id as a linked worker replaces it, and the older connection is closed. Two workers with the same name and different ids are both linked. (`a_worker_id_links_once_and_names_may_repeat`)
- [x] One connection links one worker: a second, different worker id on it is refused with `forbidden`. (`one_connection_links_one_worker`)
- [x] A worker id belongs to the paired device that first registered it since the central host started. Another paired device registering the same id is refused with `forbidden`, and the real worker keeps its link. Removing that device (revoked on the central host, or unpaired by itself) releases its ids, so the same Mac pairing again links with its worker id. (`another_paired_device_cannot_take_a_workers_id`, `a_mac_removed_and_paired_again_links_with_its_worker_id`)

### Registration and liveness (central host)

- [x] `worker.register` carries: (`a_linked_worker_is_listed_on_the_central_host_with_its_projects`)
  - `id` and `name`;
  - `os` and `arch` (`macos`/`linux`, `arm64`/`x86_64`);
  - `cores`;
  - `version`;
  - `projects`: the worker's projects, each with its identity and path.

  The worker registers again, with current values, every time it links, and at once when `link.set` renames it while linked. (`a_new_name_reaches_the_central_host_while_linked`) A registration the central host refuses, such as a second Mac with a copied `link.json` and so the same worker id, puts the link in state `error` with the central host's message, which waits for a retry. (`a_second_mac_with_the_same_worker_id_says_so_and_waits`) A device that removed itself cannot register on the connection that stays open a moment for the reply. (`a_mac_that_removed_itself_cannot_register_on_its_closing_connection`)
- [x] `worker.list` returns every linked worker with those fields, plus `connected_since` and `rtt_ms`. The event `workers.changed` fires when a worker registers or disconnects. (`a_linked_worker_is_listed_on_the_central_host_with_its_projects`, `turning_the_link_off_drops_the_worker_at_once_and_a_restarted_central_host_gets_it_back`)
- [x] The central host sends `worker.ping` over each worker's connection every 10 s. This is the first request that goes from the central host to a worker. `rtt_ms` is the last round trip in milliseconds. (`a_linked_worker_is_listed_on_the_central_host_with_its_projects`, `the_central_hosts_requests_start_at_id_1_and_a_worker_manages_no_devices`)
- [x] Requests from the central host to a worker are numbered from 1. Id 0 stays reserved for an error that ends the link, which `moonlet-link` reports as the host's failure. (`the_central_hosts_requests_start_at_id_1_and_a_worker_manages_no_devices`, `a_request_from_the_daemon_gets_the_handlers_answer_with_the_same_id`)
- [x] A worker that misses 3 pings in a row is disconnected and removed from `worker.list`, about 30 s after it stops answering. A sleeping laptop does not close its connection, so the pings are what notice a closed lid. (`a_worker_that_stops_answering_pings_is_dropped`)
- [x] A worker whose connection closes is removed from `worker.list` at once. A `worker.register` that arrives as its connection closes is refused, so no worker stays listed on a connection that is gone until its pings fail (2026-11-18; `a_worker_registering_on_a_connection_that_closed_is_not_listed`). (`turning_the_link_off_drops_the_worker_at_once_and_a_restarted_central_host_gets_it_back`)

### Project identity

- [x] Every project has an `identity {origin, root}`. (`a_project_has_an_identity_without_credentials`, `projects_saved_without_an_identity_get_one_on_start`)
  - It is computed when the project is added, and refreshed on each daemon start. The origin is read again every start, as a remote can move: a repository without an `origin` remote gets `null`, and a folder that cannot be read keeps the origin it had. The root never changes, so it is read only while it is `null`. (`a_projects_origin_is_read_again_on_start`, `projects_saved_without_an_identity_get_one_on_start`)
  - `project.list` returns it.
  - `project.identity {path}` returns the identity of any folder.
- [x] `origin` normalizes the `origin` remote. Worked examples (`origins_normalize_as_in_the_worked_examples`):

  | `git remote get-url origin` | `origin` |
  |---|---|
  | `https://github.com/1devstudio/moonlet.git` | `github.com/1devstudio/moonlet` |
  | `git@github.com:1devstudio/moonlet.git` | `github.com/1devstudio/moonlet` |
  | `ssh://git@github.com/1devstudio/moonlet` | `github.com/1devstudio/moonlet` |
  | `ssh://git@github.com:22/1devstudio/moonlet.git/` | `github.com/1devstudio/moonlet` |
  | `https://user:token@GitHub.com/1devstudio/moonlet.git` | `github.com/1devstudio/moonlet` |
  | `https://gitlab.example.com:8443/team/app.git` | `gitlab.example.com:8443/team/app` |
  | `https://github.com/acme/shop.git?access_token=secret` | `github.com/acme/shop` |
  | `https://github.com/acme/shop#readme` | `github.com/acme/shop` |
  | `git@github.com:acme/shop.git?access_token=secret` | `github.com/acme/shop` |
  | `/Users/alex/src/app` (a local path) | `null` |
  | (no `origin` remote) | `null` |

  The rules behind the examples:
  - credentials, the scheme and the user are removed;
  - the host is lowercased;
  - a port is kept only when it is not the scheme's default;
  - a query or fragment is removed, since it may carry a token;
  - a trailing `.git` or `/` is removed;
  - the path's case is kept.
- [x] `root` is the root commit of `HEAD`'s history. (`the_root_is_the_oldest_root_commit`, `a_repository_has_its_origin_and_root_and_a_shallow_or_empty_one_no_root`) Worked example: this repository's root is `4171b03ff0d2bd434751f17bc9d34da784f97e72`.
  - With several roots (merged histories), it is the oldest by committer date, with ties broken by the smallest hash.
  - A shallow clone (`git rev-parse --is-shallow-repository` prints `true`) and a repository with no commits have `root: null`. A shallow clone's boundary commits look like roots but are not.
- [x] Two projects are the same project when their roots are equal and not `null`, and their origins are equal (two `null` origins count as equal). A local clone without an origin therefore never matches a fork that happens to share its root. (`same_project_needs_a_known_root_and_the_same_origin`)
- [x] Only the normalized `origin` is stored or sent. A token in a remote URL never appears in `project.list`, `project.identity` or `worker.list`. (`a_project_has_an_identity_without_credentials`, `a_linked_worker_is_listed_on_the_central_host_with_its_projects`)

## UI

- **Settings › Hosts:** each host paired over the tailnet gets a button named for what it does: **Make central host**, or **Clear central host** on the central host's row, whose name also has a **Central host** tag beside it. SSH hosts do not (ADR 0011). At most one host is the central host; making another one moves it, and **Clear central host** clears it. Removing the central host from this Mac's list clears it too. While this Mac has a central host and another paired host could be made it, a line under **Remote hosts** says that a Mac new to the account does not take over everything yet, such as pages removed from every Mac, and to choose one already linked if possible; not before a first link. (`workerLink.test.ts` the central host choice, "says what another central host does not take over, only while one can be chosen", `worker-link.e2e.ts` "marks a paired tailnet host as the central host", "Clear central host clears it, and the link goes", "removing the central host from this Mac's list clears it")
- **Settings › Machines › Hosts › This Mac:** a **Use this Mac for heavy commands** row with a switch and a status line, one per link state:
  - "Not linked"
  - "Linking to studio-mini…"
  - "Linked to studio-mini since 10:42"
  - "Reconnecting to studio-mini…"
  - "Update moonlet on studio-mini", with **Retry** for once it is updated
  - "studio-mini no longer accepts this Mac. Pair it again." (the `refused` state)
  - any other connection error, with **Retry**

  (`workerLink.test.ts` the link's status line, `worker-link.e2e.ts`)
- The toggle's help text says it only links this Mac for now; commands are not routed yet.
- When this Mac's daemon cannot say whether a host being removed is the central host, or cannot clear it, the host is not removed and the error shows; its token never stays in use for a host the list no longer has. Choosing the central host and removing a host never interleave. (`a_host_is_forgotten_only_once_it_is_known_not_to_stay_central`)
- The row follows `link.changed`, and reads the link again whenever this Mac's daemon is back; a reading older than the last event is dropped. (`workerLink.test.ts` following the link)

## Protocol and RPCs

- **New methods:**
  - `link.get`, `link.set`, `link.retry` (local daemon);
  - `worker.register`, `worker.list` (central host);
  - `worker.ping` (central host to worker);
  - `project.identity`.
- **New events:** `link.changed` (local), `workers.changed` (central host).
- **Added 2026-11-17:** `worker.credential {replace} → {token}` (central host), asked by a member's link that authenticated with a paired Mac's token.
- **Requests both ways:** on a connection whose Hello says `moonletd-worker`, the central host may send `request` messages, and the worker answers with `response`. Other clients never receive requests.
- **Changed type:** `Project` gains `identity {origin: string | null, root: string | null}`.
- `PROTOCOL_VERSION` goes from 3 to 4.
- **Reused code:** the link is `moonlet-link`'s `Host` (ADR 0008) with the tailnet `Connector` that ADR 0011's pairing slice adds for the desktop app, so the app and the worker share it.
- **`moonlet-link` gains request handling:** a `Host` can be given a handler for `request` messages from the daemon, and it answers with `response`. The worker uses it for `worker.ping`.

## Data and config

- `$MOONLET_HOME/link.json`, mode 0600 because it holds the token:

  ```json
  {
    "central": {
      "name": "studio-mini",
      "addrs": ["100.101.102.103:47428"],
      "token": "…"
    },
    "worker": {
      "id": "7d3f1c2a-5b8e-4e61-9a0f-2c4d6e8b1f37",
      "name": "Alex's MacBook Pro",
      "enabled": true
    }
  }
  ```

- Since 2026-11-17, `link.json` has `"worker_link": true` once `central.token` is a worker link of this Mac's own; a `link.set` or `link.pair` that sets `central` clears it. On the central host, a worker link's device in `mobile.json` has `"worker_link": true`, `"minted_by"` (the paired device whose connection asked) and, until its first use, `"replaces": true`.
- `state.json`: each project gains `identity`. The migration on load fills it in for existing projects. A failure to compute one leaves `null` fields, never a failed load.
- The central host keeps its worker list in memory only. It reflects live connections and is rebuilt as workers reconnect after a central restart or a live upgrade.

## Security considerations

- The link runs inside the user's tailnet, which encrypts it, and the central host checks the device token as it does for phones (X39). A worker connects only to the addresses in `link.json`.
- `link.json` is readable by every process of the user on the Mac, agents included. Since 2026-11-17 the token in it is a worker link, which reaches only a member's work on the central host (see [The link's own credential](#the-links-own-credential)), not what the app may do there. `link.get` never returns it. The app's own token, with everything a paired Mac's app may do, is kept in the Keychain since 2026-11-19 (X57, "Where the app keeps its tokens"); `app-hosts.json` keeps only its hash.
- Linking makes the worker a daemon that answers the central host's requests. In this slice the only such request is `worker.ping`. Routed commands come later, with their own checks on the worker.
- Normalizing removes credentials from origin URLs before anything is stored or sent.
- A paired device can say `moonletd-worker` in its hello and register a worker id it knows. That is no new power: a paired device, phone or Mac, can already do everything the app can on the central host (X39). The reverse is closed: a worker link that says it is the app is still a worker link.
- On this Mac's Unix socket the `moonlet` CLI is told apart only by the client name it gives, as for phone access (X39). A process running as the user could also edit `link.json` itself, so the socket check guards against mistakes, not against such a process.

## Out of scope

Everything else in [ADR 0009](../adr/0009-central-host-workers-live-copies.md)'s later slices, including:

- the central host setup switch;
- live copies and cloning projects onto a worker ([X60](X60-keep-in-sync.md));
- routed commands, together with what only routing uses: slots, tool detection, project changes sent between reconnects, a Workers screen and renaming a worker in the UI;
- takeover and cloud workers. Phone access is ADR 0008's.

## Test plan

Every acceptance criterion maps to a test. Expected values are literals from this spec or from captured output.

- **Unit, `moonlet-core`:**
  - `normalize_origin`, using every row of the worked-example table.
  - `pick_root`, from captured `git log --format='%H %ct'` output with one root and with two roots (oldest wins), plus a timestamp tie (smallest hash wins).
  - Root on a real shallow clone (`git clone --depth 1` of a scratch repo) is `null`; root of an empty repo is `null`.
  - `same_project`:
    - equal roots and origins: same;
    - equal roots, one origin `null`: different;
    - both origins `null`: same;
    - a root that is `null`: different.
  - `moonlet-link`: a `Host` with a request handler answers a daemon's `request` with a `response` carrying the same id, tested against the fake daemon in `crates/moonlet-link/tests/link.rs`. The central host's first request to a worker has id 1.
  - `link.json`:
    - the first load creates a worker id, and later loads return the same id;
    - `link.set` cannot change the id;
    - each invalid `central` (empty name, no addrs, `studio-mini` as an addr, a 10-character token) is rejected and the file is unchanged;
    - the file's mode is 0600, and `link.get` contains no `token`;
    - the name defaults to the given computer name.
  - `moonlet-link`'s backoff sequence for successive failures is 300, 600, 1200, 2400, 4800, 5000, 5000 ms (a test added to `crates/moonlet-link`).
- **Daemon end-to-end, `crates/moonletd/tests/link.rs`:** two `TestDaemon`s with separate `MOONLET_HOME`s. The central host's tailnet listener is on 127.0.0.1 through `MOONLET_MOBILE_ADDRS`, as in `tests/mobile.rs`, and the worker's token comes from pairing with a code from the central host.
  - A linked worker appears in `worker.list` with its literal id, name, `os`, `arch`, `cores`, `version` and project identities. `link.get` says `linked`, and `link.changed` fired.
  - `rtt_ms` is filled in after the first ping.
  - A worker that stops answering pings (process stopped with SIGSTOP) is removed after 3 missed pings. The test uses a shortened ping interval through a test-only setting.
  - Killing the link removes the worker at once and fires `workers.changed`. The worker reconnects after the central daemon restarts.
  - `link.set {enabled: false}` closes the link within 1 s.
  - A fake central host on 127.0.0.1 whose `authed` reports protocol 99 and version `9.9.9` gives `needs_update` with `9.9.9`. No reconnect happens until `link.retry`.
  - Removing the worker's device on the central host gives `refused`. No reconnect happens until `link.retry` or `link.set`.
  - A second link with the same worker id replaces the first. Two workers with the same name and different ids are both listed.
  - `link.set` with one of the worker's own Tailscale addresses (injected through `MOONLET_MOBILE_ADDRS`) in `central.addrs` is rejected.
  - A project whose origin is `https://user:token@github.com/acme/shop.git` shows `github.com/acme/shop` in `project.list`, `project.identity` and `worker.list`, and the text `token` appears in none of them.
  - A daemon started on a `state.json` whose projects have no identity reports identities in `project.list`.
- **Vitest, `apps/desktop/src/lib/`:**
  - the status line text for each link state;
  - choosing a central host moves the choice, so at most one host has it, and choosing it again clears it;
  - the row's button names what it does: **Make central host**, or **Clear central host** on the central host's row.
- **e2e, `apps/desktop/e2e/specs/worker-link.e2e.ts`:** the fixture starts a second scratch daemon as the central host, listening on `::1`, and the app pairs with it. Not on 127.0.0.1: the app's own daemon in the tests counts that as one of its addresses, and a Mac never links to itself. Choosing **Make central host** and turning on **Use this Mac for heavy commands** shows "Linked to …". Saving settings is a crucial feature (X12).

## Open questions

None open. Decided on 2026-10-13, and revised for ADR 0011 on 2026-10-20:

- **Workers have an id; the name is only a label.** With names, two Macs both called "MacBook Pro" would keep replacing each other's links.
- **The link is its own connection.** It stays open for days and belongs to the daemon, which keeps running when the app is closed, so it cannot ride on the app's connection.
- **The worker uses the Mac's pairing (2026-10-20).** Pairing the daemon separately would ask the user for a second code for the same Mac. One device per Mac also means one Remove on the central host cuts both.
- **Revised 2026-11-17: the link trades the Mac's pairing for a worker link of its own.** The user still pairs once; the link asks for its own token over the connection the pairing gave it. Where the app handed the link its own token, the central host lists the Mac twice under one name, the app's device and the link's; removing the app's removes both.
- **Pings every 10 s, disconnect after 3 misses**, so a closed lid shows within about 30 s.
- **Slice 1 leaves out slots, tool detection, live project updates, the Workers screen and renaming in the UI.** Only routing uses them. A smaller slice lets every criterion have a real test.
