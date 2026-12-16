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
- [x] The login shell has 20 s to print its environment. When it exits or errors before that, or prints no `PATH` of its own making (the one it was started with does not count), the daemon tries once more. When it hit the 20 s it does not, so a shell that hangs holds the daemon back by 20 s at most. Each good capture saves its `PATH` to `login-path` in the data folder: only the daemon writes it, only from a good capture, with mode 0600, whole, and never through a link. A good capture is the `PATH`, never merged with another.
- [x] When both captures fail, the `PATH` terminals, agents and heavy commands get is, in this order: the one the daemon inherited, less the folders that are empty, relative, missing, inside a worktree, a project's checkout or session folder, a temporary folder (a project at the user's home folder or above bars nothing) or have a `node_modules` in them (links followed first; the owner and write bits of an inherited folder are not checked), when what is left has a folder beyond `/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin`, `~/.local/bin` and `/opt/homebrew/bin`; else the saved one, when `login-path` is a regular file of the daemon's user that no one else can write and is under 64 KiB, without the folders that fail those same place checks or are not owned by root or that user, or can be written by others, or by their group (on macOS a group of `admin` may write), and nothing else if none is left; else what is left of the inherited one followed by the system folders, `~/.local/bin` and `/opt/homebrew/bin` it lacks. The daemon logs which one it used and prints that `PATH`, except the saved one, which it names by its file.
- [x] A heavy command run here whose program is not found says which `PATH` it searched (only for a name looked up there that no folder of it has, run from a folder that exists).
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
- `crates/moonletd/src/launch.rs` tests: `fallback_path_keeps_the_inherited_path_after_an_upgrade`, `fallback_path_adds_the_usual_install_folders_to_launchds_path`, `fallback_path_without_an_inherited_path_or_home`, `a_failed_capture_uses_the_saved_path_when_the_inherited_one_is_bare`, `a_rich_inherited_path_beats_the_saved_one`, `a_bare_inherited_path_and_a_saved_file_that_cannot_be_used_gives_the_fallback_path`, `a_capture_that_fails_at_once_is_tried_again`, `a_capture_that_timed_out_is_not_tried_again`, `a_retry_that_times_out_is_the_last`, `a_capture_that_only_echoes_the_start_path_is_not_a_good_one`, `a_good_capture_replaces_the_saved_path_and_keeps_it_private`, `a_good_capture_is_never_merged_with_the_saved_path`, `a_link_at_the_saved_path_is_neither_used_nor_written_through`, `a_pipe_at_the_saved_path_is_not_waited_on`, `a_file_others_can_write_is_not_used`, `a_saved_path_over_the_size_limit_is_not_used`, `a_saved_path_leaves_out_folders_others_can_write`, `a_saved_path_leaves_out_worktrees_checkouts_temp_folders_and_node_modules`, `a_link_to_a_barred_folder_is_left_out`, `a_saved_path_leaves_out_empty_relative_and_missing_folders`, `a_saved_path_with_no_folder_to_trust_is_not_used`, `the_log_names_the_saved_file_and_never_prints_its_path`, `barred_folders_are_the_worktrees_the_checkouts_and_the_temp_folders`, `a_project_at_the_users_home_or_above_does_not_bar_the_tools_in_it`, `bare_means_nothing_beyond_the_system_and_install_folders`, `an_inherited_path_loses_empty_relative_missing_barred_and_node_modules_folders_and_nothing_else`, `a_link_into_a_barred_folder_is_left_out_of_the_inherited_path`, `an_inherited_folder_a_group_can_write_stays`, `an_inherited_path_that_is_bare_once_filtered_gives_the_saved_one`, `the_fallback_path_does_not_bring_a_dropped_folder_back`, `group_write_is_allowed_only_for_admin_on_macos`.
- `crates/moonletd/tests/exec.rs`: `a_program_only_the_saved_login_path_reaches_is_found`, `a_rich_inherited_path_runs_before_the_saved_one`, `a_saved_folder_others_can_write_is_not_searched`, `a_program_not_found_says_which_path_was_searched`, `a_program_that_is_not_executable_does_not_blame_the_path`, `a_program_whose_interpreter_is_missing_does_not_blame_the_path`, `a_program_given_with_a_folder_does_not_blame_the_path`; `crates/moonletd/src/exec.rs`: `a_program_that_could_not_start_blames_the_path_only_when_the_path_is_what_failed`.
- `crates/moonletd/tests/daemon.rs`: `a_slow_login_shell_leaves_the_inherited_path` (one wait of 20 s, no retry).
