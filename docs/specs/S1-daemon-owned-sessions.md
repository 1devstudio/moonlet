# S1: Daemon-owned sessions

- **Status:** implemented
- **Priority / phase:** P0 · phase 1
- **PRD refs:** S1, goal 1, journey J2
- **Related ADRs:** [0002](../adr/0002-rust-daemon-own-pty.md)

## Summary

Every PTY is owned by `moonletd`, a background process separate from the app. If the app quits or crashes, the daemon and every session keep running.

## Behaviour and acceptance criteria

- [x] `moonletd daemon` listens on `~/.moonlet/run/moonletd.sock`. The directory is `0700`, the socket is `0600`, and connections from another uid are rejected.
- [x] A second daemon refuses to start while one is answering on the socket; a stale socket file is replaced.
- [x] `moonletd start` and `moonletd proxy` start the daemon detached in its own session (`setsid`) when it is not running.
- [x] Closing a client connection detaches it from its sessions and never kills them.
- [x] The daemon captures the user's login-shell environment once at startup, so PTYs and git use the same `PATH` as a normal terminal. The login shell runs from a clean environment with only an allowlist (HOME, USER, LOGNAME, SHELL, TMPDIR, LANG, LC_*, SSH_AUTH_SOCK, DISPLAY, XDG_RUNTIME_DIR), so tokens and session markers of whatever process started the daemon (e.g. an agent's `CLAUDE_CODE_*`) never reach terminals. Environments handed over in a live upgrade are scrubbed of agent markers.
- [x] The login shell has 20 s to print its environment. When it does not, or prints no `PATH` of its own making (the one it was started with does not count), the daemon tries once more. Each good capture saves its `PATH` to `login-path` in the data folder (mode 0600, written whole, never through a link). When both captures fail, terminals, agents and heavy commands get that saved `PATH`, if the file is a regular file of the daemon's user that no one else can write, holds only absolute folders and is under 64 KiB; else the `PATH` the daemon inherited (after a live upgrade, the one the old daemon captured), followed by any of `/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin`, `~/.local/bin` and `/opt/homebrew/bin` it lacks. The daemon logs which one it used, and that `PATH`.
- [x] A heavy command run here whose program is not found says which `PATH` it searched (not when the program was found but could not start).
- [x] Each PTY gets `TERM=xterm-256color`, `COLORTERM=truecolor`, `TERM_PROGRAM=moonlet`, `MOONLET_SESSION_ID`, `MOONLET_SOCK`, and `MOONLET_WORKSPACE_ID` when it belongs to a workspace.
- [x] Process exit is reported with its code or signal (`session.exited`); the record stays until it is removed.
- [x] Clients with a different protocol version get a `protocol_mismatch` error, not undefined behaviour.

## Protocol and RPCs

`daemon.info`, `daemon.shutdown`, `session.create|list|kill|resize|write`, Input/Output frames. See [protocol](../protocol.md).

## Security considerations

Socket permissions plus a peer-uid check. There is no TCP listener. The PTY environment is built explicitly from the captured login environment.

## Out of scope

- launchd registration ([S1b](S1b-launchd.md)).
- Live upgrade ([S3](S3-live-upgrade.md)).

## Test plan

- `crates/moonlet-core/src/session.rs` tests: spawn, exit codes, attention events.
- `crates/moonletd/tests/daemon.rs`: socket permissions, protocol mismatch, survive disconnect.
- `crates/moonletd/src/launch.rs` tests: `fallback_path_keeps_the_inherited_path_after_an_upgrade`, `fallback_path_adds_the_usual_install_folders_to_launchds_path`, `fallback_path_without_an_inherited_path_or_home`, `a_failed_capture_uses_the_saved_path`, `a_capture_that_fails_once_is_tried_again`, `a_good_capture_replaces_the_saved_path_and_keeps_it_private`, `a_link_at_the_saved_path_is_neither_used_nor_written_through`, `a_pipe_at_the_saved_path_is_not_waited_on`, `a_capture_that_only_echoes_the_start_path_is_not_a_good_one`, `a_saved_path_with_an_empty_or_relative_entry_is_not_used`, `a_saved_path_over_the_size_limit_is_not_used`, `a_file_others_can_write_is_not_used`.
- `crates/moonletd/tests/exec.rs`: `a_program_only_the_saved_login_path_reaches_is_found`, `a_program_not_found_says_which_path_was_searched`, `a_program_that_is_not_executable_does_not_blame_the_path`, `a_program_whose_interpreter_is_missing_does_not_blame_the_path`.
- `crates/moonletd/tests/daemon.rs`: `a_slow_login_shell_leaves_the_inherited_path`.
