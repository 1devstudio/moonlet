#!/bin/bash
# qa-env.sh: the QA test environment in one command, and its teardown in another.
# See scripts/qa-env/README.md. Never touches ~/.moonlet, a real daemon or the real
# Claude: everything runs from one scratch run folder, under `env -i`.
set -uo pipefail

QA=$(cd "$(dirname "$0")" && pwd -P)
REPO=$(cd "$QA/../.." && pwd -P)

usage() {
  cat <<EOF
usage:
  qa-env.sh up [options]           build, then start the environment in a new run folder
  qa-env.sh status [--root DIR]    what is running
  qa-env.sh down [--root DIR] [--keep-build | --purge]
                                   revoke the phones, stop what up started, remove the build
                                   output up made (--keep-build keeps it, for a re-check);
                                   --purge also removes the run folder (kept by default, for review)
  qa-env.sh restart-daemon [--root DIR] [--daemon BIN]
                                   restart the scratch daemon, e.g. with the --compare build
  qa-env.sh check [--root DIR]     run up's checks again on what runs (ps eww, listeners, claude, worktree)
  qa-env.sh check-claude [--root DIR]
                                   check that the run's claude is the stub (as before any start)

up options:
  --root DIR          the run folder (new or empty; default: a new one under \$TMPDIR)
  --worktree DIR      the checkout under test (default: this one)
  --node PATH         Node 24 (default: node on PATH)
  --no-build          skip every build: pnpm install, pnpm e2e:build, the phone bridge
  --min-free GB       refuse to build with less than this free on the checkout's volume
                      (default $MIN_FREE, 0 for no limit, at most 999999)
  --compare COMMIT    also build moonletd from COMMIT, to <root>/compare/moonletd
  --seed FILE         seed workspaces, projects, teammates and wiki pages (seed.example.json)
  --phones N          headless phones to pair (default 1); --no-phones for none
  --no-app            no desktop app
  --no-daemon         only the listener (no daemon, app, phones or seed)
  --real-claude PATH  put a wrapper of the real claude first on PATH instead of the stub
  --tz TZ             the daemon's TZ
  --vite-port N --wd-port N --phone-port N --listener-port N --mobile-port N
                      ports (default 1441, 4564, 4590, 8799; mobile 0 = any free one, 0 for no other)
Every MOONLET_TEST_* variable set when up runs is passed to the daemon.
--root defaults to \$QA_ROOT (set by sourcing <root>/env.sh) for status, check, down, restart-daemon and check-claude.
EOF
}

say() { echo "qa-env: $*"; }
# A value as shell input, for the files up writes that are sourced or run later:
# a path with a space, a quote or a $ in it stays one word.
q() { printf '%q' "$1"; }
die() { echo "qa-env: $*" >&2; exit 1; }
# Fails up (or another command) here; up's result goes to <run>/up.status for status.
fail() {
  echo "qa-env: FAILED: $*" >&2
  if [ -n "${ROOT:-}" ] && [ -f "$ROOT/env.sh" ]; then
    [ "$CMD" = up ] && echo "up: FAILED at $(date '+%F %T'): $*" > "$ROOT/up.status"
    echo "qa-env: what runs: $0 status --root $ROOT; take it down with: $0 down --root $ROOT" >&2
  fi
  exit 1
}

# An absolute path with the links of every part that exists resolved.
resolve() {
  local p=$1 rest=""
  case $p in /*) ;; *) p="$PWD/$p" ;; esac
  while [ ! -d "$p" ]; do rest="/$(basename "$p")$rest"; p=$(dirname "$p"); done
  p=$(cd "$p" && pwd -P)
  [ "$p" = / ] && p=""
  echo "$p$rest"
}

# Refuses a run folder that is, holds or lies in a real moonlet home.
guard_root() {
  local given=$1 r home
  case "/$given/" in */../* | */./*) die "refusing $given: no . or .. parts in the run folder" ;; esac
  r=$(resolve "$given")
  [ -n "$r" ] && [ "$r" != / ] || die "refusing $given: it is /"
  [ -n "${HOME:-}" ] || die "HOME is not set"
  for home in "$HOME/.moonlet" ${REAL_MOONLET_HOME:+"$REAL_MOONLET_HOME"}; do
    home=$(resolve "$home")
    case "$r/" in "$home/"*) die "refusing $given: it is inside the real moonlet home $home" ;; esac
    case "$home/" in "$r/"*) die "refusing $given: it holds the real moonlet home $home" ;; esac
  done
  echo "$r"
}

# The folders up's builds make under the checkout's target/. Only these are ever
# removed, and only when up recorded (in <run>/build-output.txt) that it made them.
BUILD_OUTPUT="e2e qa-bridge qa-compare"

human() { awk -v k="$1" 'BEGIN { if (k >= 1048576) printf "%.1f GB", k / 1048576; else printf "%d MB", k / 1024 }'; }
size_of() { human "$(du -sk "$1/." 2>/dev/null | awk '{ print $1 }')"; }
free_kb() { df -Pk "$WT" | awk 'NR == 2 { print $4 }'; }
free_gb() { awk -v k="$(free_kb)" 'BEGIN { printf "%.1f", k / 1048576 }'; }
say_free() { say "free space: $(free_gb) GB $1"; }
recorded() { grep -qxF "$1" "$ROOT/build-output.txt" 2>/dev/null; }

# A link can lead to another checkout's output: what is behind one is never ours.
linked() { [ -L "$WT/target" ] || [ -L "$WT/target/$1" ]; }

# Just before a build that makes target/<name>: records it, unless it is there already.
record_output() { [ -e "$WT/target/$1" ] || linked "$1" || recorded "$1" || echo "$1" >> "$ROOT/build-output.txt"; }

# The user's processes that run from folder $1: their program, a library or their
# working folder is in it, or they hold a cargo build's lock there. Fails when lsof
# lists no process at all: it always lists this shell, so the check did not run.
running_from() {
  { lsof -nP -u "$(id -u)" -F pfn 2>/dev/null || true; } | DIR="$1" awk '
    { v = substr($0, 2) }
    /^p/ { pid = v; listed = 1 }
    END { exit !listed }
    /^f/ { fd = v }
    /^n/ && index(v "/", ENVIRON["DIR"] "/") == 1 && (fd == "txt" || fd == "cwd" || v ~ /\/\.cargo[a-z-]*lock$/) && !seen[pid]++ { printf "%s%s", sep, pid; sep = " " }'
}

# What down does with target/<name>: gone, link, remove or before (there before up).
fate() {
  if [ ! -e "$WT/target/$1" ]; then echo gone
  elif linked "$1"; then echo link
  elif recorded "$1"; then echo remove
  else echo before; fi
}

# down's part: removes what up recorded, and says what it leaves; $1 is set when a
# process of the run is left. Returns 1 when a folder has to wait for a later down.
# A name is dropped from the record once its folder is gone: one made later is not
# this run's.
remove_output() {
  local left=$1 name d size kept="" busy result=0
  if [ ! -d "$WT" ]; then say "the checkout $WT is gone: no build output to remove"; return 0; fi
  while IFS= read -r name; do
    case " $BUILD_OUTPUT " in *" $name "*) [ -n "$name" ] && continue ;; esac
    say "build output: \"$name\" in the record is not a folder up builds; ignored"
  done < <(cat "$ROOT/build-output.txt" 2>/dev/null)
  for name in $BUILD_OUTPUT; do
    d=$WT/target/$name
    case $(fate "$name") in
      gone) forget_output "$name" ;;
      link) say "build output: kept $d ($(size_of "$d")): reached through a link" ;;
      before) say "build output: kept $d ($(size_of "$d")): was there before up" ;;
      remove)
        size=$(size_of "$d")
        if [ $KEEP_BUILD = 1 ]; then say "build output: kept $d ($size): --keep-build"; kept=1; continue; fi
        busy=$(running_from "$d") || busy="?"
        if [ -n "$left" ]; then say "build output: kept $d ($size): a process of this run is left"; result=1
        elif [ "$busy" = "?" ]; then say "build output: kept $d ($size): could not check what runs from it (lsof)"; result=1
        elif [ -n "$busy" ]; then say "build output: kept $d ($size): pid $busy runs from it"; result=1
        elif rm -rf "$d"; then forget_output "$name"; say "build output: removed $d ($size)"
        else say "build output: $d could not be removed"; result=1; fi ;;
    esac
  done
  [ -z "$kept" ] || say "remove it with: $0 down --root $ROOT"
  say_free "after down"
  return $result
}
forget_output() {
  local f="$ROOT/build-output.txt"
  if recorded "$1"; then { grep -vxF "$1" "$f" || true; } > "$f.new" && mv "$f.new" "$f"; fi
}

port_busy() { lsof -nP -iTCP:"$1" -sTCP:LISTEN >/dev/null 2>&1; }

# Whether pid runs in this run: its environment has the scratch HOME (or, for a
# build, which keeps the real HOME, QA_ROOT), or (for platform binaries such as
# /bin/bash, whose environment ps cannot show) its command line names the run folder.
ours() {
  local line
  line=$(ps eww -o command= -p "$1" 2>/dev/null) || return 1
  case " $line " in *" HOME=$UH "* | *" QA_ROOT=$ROOT "* | *" $ROOT/"* | *" $ROOT "*) return 0 ;; esac
  return 1
}
# The daemon and the app also have this run's MOONLET_HOME.
ours_moonlet() {
  ours "$1" || return 1
  case " $(ps eww -o command= -p "$1" 2>/dev/null) " in *" MOONLET_HOME=$H "*) return 0 ;; esac
  return 1
}

descendants() {
  local c
  for c in $(ps -axo pid=,ppid= | awk -v p="$1" '$2 == p { print $1 }'); do echo "$c"; descendants "$c"; done
}

# Stops a process up started, by its saved pid, and its children; only after
# checking that it is this run's.
stop_pid() {
  local name=$1 check=${2:-ours} f="$ROOT/pids/$1.pid" pid kids k i alive
  [ -f "$f" ] || return 0
  pid=$(cat "$f")
  if ! kill -0 "$pid" 2>/dev/null; then rm -f "$f"; say "$name: not running"; return 0; fi
  if ! $check "$pid"; then rm -f "$f"; say "$name: pid $pid is not this run's; left alone"; return 0; fi
  kids=$(descendants "$pid" | tr '\n' ' ')
  kill "$pid" 2>/dev/null
  for k in $kids; do ours "$k" && kill "$k" 2>/dev/null; done
  for i in $(seq 50); do
    alive=""; for k in $pid $kids; do kill -0 "$k" 2>/dev/null && alive="$alive $k"; done
    [ -z "$alive" ] && break; sleep 0.1
  done
  for k in $alive; do ours "$k" && kill -9 "$k" 2>/dev/null; done
  rm -f "$f"
  say "$name: stopped $pid${kids:+ (and ${kids% })}"
}

# The pid of this run's up, if it still runs. The pid counts as up's only while it
# has up's start time: a pid can be used again.
up_pid() {
  local st p started
  st=$(cat "$ROOT/up.status" 2>/dev/null)
  case $st in "up: running, pid "*"(started "*) ;; *) return 1 ;; esac
  p=${st#up: running, pid }; p=${p%%[ ,]*}
  started=${st#*(started }; started=${started%%)*}
  [ "$(ps -o lstart= -p "$p" 2>/dev/null)" = "$started" ] && echo "$p"
}

rpc() { QA_SOCK="$H/run/d.sock" QA_HOME="$H" "$NODE" "$QA/rpc.mjs" call "$@"; }
# json '<js expression of v>': that expression (always one written in this
# script, never data) of the JSON read from stdin.
# Input that is not JSON (rpc.mjs prints "ERROR <why>" when a call fails) is one short line, not a stack.
json() { "$NODE" -e 'let s="";process.stdin.on("data",d=>s+=d).on("end",()=>{let j;try{j=JSON.parse(s)}catch{console.error("qa-env: not a JSON answer: "+s.trim().split("\n")[0].slice(0,200));process.exit(1)}const r=new Function("v","return ("+process.argv[1]+")")(j);console.log(typeof r==="string"?r:JSON.stringify(r))})' "$1"; }
# rpc_value '<js expression of v>' <method> [json]: that expression of the call's answer. When the
# call fails, prints its error as one line, without "ERROR ", and returns 1.
rpc_value() {
  local expr=$1 out; shift
  out=$(rpc "$@") || { out=${out%%$'\n'*}; echo "${out#ERROR }"; return 1; }
  printf '%s' "$out" | json "$expr"
}
daemon_up() { [ -f "$ROOT/pids/daemon.pid" ] && ours_moonlet "$(cat "$ROOT/pids/daemon.pid")"; }

# The environment the daemon and the app get, under env -i: the same for both,
# PATH included.
base_env() {
  ENVV=(HOME="$UH" USER="$USER" LOGNAME="${LOGNAME:-$USER}" SHELL=/bin/zsh TMPDIR="$TMPDIR" LANG=en_US.UTF-8
    PATH="$BIN:/usr/bin:/bin:/usr/sbin:/sbin" MOONLET_HOME="$H" MOONLET_SOCK="$H/run/d.sock" MOONLET_BIN_DIR="$E"
    MOONLET_TAILSCALE=/nonexistent/tailscale MOONLET_MOBILE_ADDRS=127.0.0.1 GIT_ALLOW_PROTOCOL=file)
}

# What `claude` the daemon's login shell finds: it builds the PATH agents and
# probes use. As moonletd runs it (launch.rs): the passed-through variables only,
# starting from the system PATH.
login_claude() {
  env -i HOME="$UH" USER="$USER" LOGNAME="${LOGNAME:-$USER}" SHELL=/bin/zsh TMPDIR="$TMPDIR" LANG=en_US.UTF-8 \
    PATH=/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin /bin/zsh -l -i -c 'command -v claude' 2>/dev/null | tail -1
}

# Refuses to go on unless the PATH-first bin folder's claude is the stub, run and
# seen to answer as one (or, with --real-claude, the logging wrapper), and the
# daemon's login shell finds that one. Run before the daemon or the app starts.
claude_gate() {
  local what=$1 out code found
  [ -x "$BIN/claude" ] || fail "refusing to start $what: no $BIN/claude"
  if [ "$QA_REAL_CLAUDE" = 1 ]; then
    grep -q '^# The real claude, for real claude -p runs only' "$BIN/claude" || fail "refusing to start $what: $BIN/claude is not the logging wrapper"
  else
    out=$(env -i PATH=/usr/bin:/bin "$BIN/claude" qa-env-gate 2>&1 >/dev/null); code=$?
    [ "$code" = 1 ] && [ "$out" = "QA stub: no Claude in this run" ] \
      || fail "refusing to start $what: $BIN/claude is not the stub (exit $code, stderr \"$out\")"
  fi
  found=$(login_claude)
  [ "$found" = "$BIN/claude" ] || fail "refusing to start $what: its login shell finds claude at '$found', not $BIN/claude"
  say "claude for $what: $BIN/claude ($([ "$QA_REAL_CLAUDE" = 1 ] && echo 'REAL, logging wrapper' || echo 'the stub, verified'))"
}

start_daemon() {
  local bin=$1 extra=() kv i
  claude_gate daemon
  while IFS= read -r kv; do [ -n "$kv" ] && extra+=("$kv"); done < "$ROOT/daemon.env"
  base_env
  env -i "${ENVV[@]}" MOONLET_TEST_APP_EXE="$NODE" RUST_LOG=info ${extra[@]+"${extra[@]}"} \
    nohup "$bin" daemon >> "$ROOT/logs/daemon.log" 2>&1 &
  for i in $(seq 60); do [ -S "$H/run/d.sock" ] && rpc workspace.list >/dev/null 2>&1 && break; sleep 0.5; done
  rpc workspace.list >/dev/null 2>&1 || fail "the daemon did not answer workspace.list (logs/daemon.log)"
  echo "$(cat "$H/run/d.pid")" > "$ROOT/pids/daemon.pid"
  ours_moonlet "$(cat "$ROOT/pids/daemon.pid")" || fail "the daemon's pid does not show this run's HOME and MOONLET_HOME"
  say "daemon: pid $(cat "$ROOT/pids/daemon.pid"), $bin"
}

# The daemon up started, and one the app may have started on this home since.
stop_daemon() {
  stop_pid daemon ours_moonlet
  if [ -f "$H/run/d.pid" ] && kill -0 "$(cat "$H/run/d.pid")" 2>/dev/null; then
    echo "$(cat "$H/run/d.pid")" > "$ROOT/pids/daemon.pid" && stop_pid daemon ours_moonlet
  fi
}

# Processes still running with this run's HOME, from any parent.
# (The pattern goes to awk in its environment: on its command line, awk would match itself.)
# awk gets the path alone: given " HOME=<uh> " whole, it would match its own
# environment, which ps eww shows where SIP is off (a CI runner).
leftovers() { ps eww -axo pid=,command= 2>/dev/null | U=$UH awk 'index($0 " ", " HOME=" ENVIRON["U"] " ") { printf "%s ", $1 }'; }

load_root() {
  [ -n "${ROOT_ARG:-${QA_ROOT:-}}" ] || die "which run? give --root DIR (up printed it)"
  ROOT=$(guard_root "${ROOT_ARG:-$QA_ROOT}") || exit 1
  if [ ! -f "$ROOT/.qa-env" ]; then say "no qa-env run in $ROOT; nothing to do"; exit 0; fi
  # shellcheck disable=SC1091
  . "$ROOT/env.sh"
  H=$QA_H UH=$QA_UH E=$QA_E NODE=$QA_NODE WT=$QA_WT BIN=$QA_BIN
}

# --- arguments

CMD=${1:-}; [ $# -gt 0 ] && shift
ROOT_ARG="" WT="" NODE="" BUILD=1 COMPARE="" SEED="" PHONES=1 APP=1 DAEMON=1 REAL_CLAUDE="" TZ_ARG=""
VITE_PORT=1441 WD_PORT=4564 PHONE_PORT=4590 LISTENER_PORT=8799 MOBILE_PORT=0 PURGE=0 KEEP_BUILD=0 MIN_FREE=18 DAEMON_BIN=""
need() { [ $# -ge 2 ] && [ -n "$2" ] || die "$1 needs a value"; }
while [ $# -gt 0 ]; do
  case $1 in
    --root) need "$@"; ROOT_ARG=$2; shift ;;
    --worktree) need "$@"; WT=$2; shift ;;
    --node) need "$@"; NODE=$2; shift ;;
    --no-build) BUILD=0 ;;
    --compare) need "$@"; COMPARE=$2; shift ;;
    --seed) need "$@"; SEED=$(resolve "$2"); shift ;;
    --phones) need "$@"; PHONES=$2; shift ;;
    --no-phones) PHONES=0 ;;
    --no-app) APP=0 ;;
    --no-daemon) DAEMON=0 APP=0 PHONES=0 ;;
    --real-claude) need "$@"; REAL_CLAUDE=$2; shift ;;
    --tz) need "$@"; TZ_ARG=$2; shift ;;
    --vite-port) need "$@"; VITE_PORT=$2; shift ;;
    --wd-port) need "$@"; WD_PORT=$2; shift ;;
    --phone-port) need "$@"; PHONE_PORT=$2; shift ;;
    --listener-port) need "$@"; LISTENER_PORT=$2; shift ;;
    --mobile-port) need "$@"; MOBILE_PORT=$2; shift ;;
    --daemon) need "$@"; DAEMON_BIN=$2; shift ;;
    --min-free) need "$@"; MIN_FREE=$2; shift ;;
    --purge) PURGE=1 ;;
    --keep-build) KEEP_BUILD=1 ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; die "unknown option $1" ;;
  esac
  shift
done

# The session's real moonlet home is guarded too; then no MOONLET_* or JAUNT_*
# variable of the calling session reaches anything started here, except the
# MOONLET_TEST_* ones up passes to the daemon.
REAL_MOONLET_HOME=${MOONLET_HOME:-}
PASS=$(env | grep -E '^MOONLET_TEST_[A-Z0-9_]+=' | grep -v '^MOONLET_TEST_APP_EXE=' || true)
for v in $(env | sed -nE 's/^((MOONLET|JAUNT)_[A-Za-z0-9_]*)=.*/\1/p'); do unset "$v"; done
TMPDIR=${TMPDIR:-/tmp}
# Nor does a target folder of the caller's: each build goes where down looks for it.
unset CARGO_TARGET_DIR CARGO_BUILD_TARGET_DIR CARGO_BUILD_BUILD_DIR

# --- up

cmd_up() {
  local p busy="" i url dev n v

  WT=$(resolve "${WT:-$REPO}")
  [ -d "$WT/.git" ] || [ -f "$WT/.git" ] || die "$WT is not a git checkout"
  NODE=${NODE:-$(command -v node || true)}
  [ -x "$NODE" ] || die "no node: give --node PATH"
  case $("$NODE" --version) in v24.*) ;; *) say "warning: $NODE is $("$NODE" --version); .nvmrc says 24" ;; esac
  case $MIN_FREE in '' | *[!0-9]* | ???????*) die "--min-free needs a whole number of GB, at most 6 digits" ;; esac
  case $PHONES in '' | *[!0-9]*) die "--phones needs a number" ;; esac
  # Only the phone listener (--mobile-port) can be told to take any free port: the others
  # are waited for, probed and recorded by their number.
  for v in listener:$LISTENER_PORT vite:$VITE_PORT wd:$WD_PORT phone:$PHONE_PORT; do
    [ "${v#*:}" != 0 ] || die "refusing --${v%%:*}-port 0: 0, any free port, is only for --mobile-port"
  done
  [ "$DAEMON" = 1 ] || { APP=0; PHONES=0; SEED=""; }
  [ -z "$COMPARE" ] || [ "$BUILD" = 1 ] || die "--compare builds a daemon: it cannot go with --no-build"
  if [ -n "$COMPARE" ] && linked qa-compare; then die "refusing --compare: $WT/target/qa-compare is reached through a link, and its src is emptied first"; fi
  if [ -n "$COMPARE" ] && [ -e "$WT/target/qa-compare" ]; then
    die "refusing --compare: $WT/target/qa-compare was there before up, and its src is emptied first. Remove it yourself, or take it down with the run that made it: $0 down --root <the run that made it>"
  fi
  if [ -n "$REAL_CLAUDE" ]; then
    REAL_CLAUDE=$(resolve "$REAL_CLAUDE")
    [ -f "$REAL_CLAUDE" ] && [ -x "$REAL_CLAUDE" ] || die "--real-claude $REAL_CLAUDE is not an executable"
  fi

  if [ -n "$ROOT_ARG" ]; then
    ROOT=$(guard_root "$ROOT_ARG") || exit 1
    [ ! -e "$ROOT" ] || [ -z "$(ls -A "$ROOT" 2>/dev/null)" ] || die "refusing $ROOT: not empty (each run gets its own folder)"
  else
    guard_root "$TMPDIR/moonlet-qa" >/dev/null || exit 1
  fi

  # The ports of the components that run: two on one would fail later, when the second
  # cannot bind. The phone listener's 0 (any free port) is left out: it is never a duplicate.
  local ports=("$LISTENER_PORT") dup
  [ $APP = 1 ] && ports+=("$WD_PORT")
  [ "$PHONES" -gt 0 ] && ports+=("$VITE_PORT" "$PHONE_PORT")
  [ "$DAEMON" = 1 ] && [ "$MOBILE_PORT" != 0 ] && ports+=("$MOBILE_PORT")
  dup=$(printf '%s\n' "${ports[@]}" | sort | uniq -d | tr '\n' ' ')
  [ -z "$dup" ] || die "refusing to start: port ${dup% } is given to two components (see --*-port)"
  for p in "${ports[@]}"; do
    port_busy "$p" && busy="$busy $p"
  done
  [ -z "$busy" ] || die "refusing to start: port(s)$busy busy (see --*-port)"
  local browsers=${PLAYWRIGHT_BROWSERS_PATH:-$HOME/Library/Caches/ms-playwright}
  if [ "$PHONES" -gt 0 ]; then
    PLAYWRIGHT_BROWSERS_PATH=$browsers "$NODE" -e "const p=require('$REPO/node_modules/playwright-core').webkit.executablePath(); process.exit(require('fs').existsSync(p)?0:1)" \
      || die "no Playwright WebKit in $browsers: run pnpm install here, then pnpm exec playwright-core install webkit (with the same PLAYWRIGHT_BROWSERS_PATH)"
  fi
  [ $BUILD = 0 ] || [ "$(free_kb)" -ge $((10#$MIN_FREE * 1048576)) ] \
    || die "refusing to start: $(free_gb) GB free on the volume of $WT, and the limit is $MIN_FREE GB (--min-free GB changes it, 0 switches it off)"

  if [ -n "$ROOT_ARG" ]; then mkdir -p "$ROOT"; else ROOT=$(mktemp -d "$TMPDIR/moonlet-qa.XXXXXX") && ROOT=$(guard_root "$ROOT") || exit 1; fi
  H=$ROOT/h UH=$ROOT/uh E=$WT/target/e2e/debug
  BIN=$ROOT/bin-stub QA_REAL_CLAUDE=0
  [ -n "$REAL_CLAUDE" ] && BIN=$ROOT/bin-real QA_REAL_CLAUDE=1
  mkdir -p "$H" "$UH" "$BIN" "$ROOT/logs" "$ROOT/pids" "$ROOT/trash" "$ROOT/downloads" "$ROOT/shots" "$ROOT/tmp" "$ROOT/proj"
  touch "$ROOT/.qa-env"
  echo "up: running, pid $$ (started $(ps -o lstart= -p $$)), since $(date '+%F %T')" > "$ROOT/up.status"
  echo "{ \"enabled\": false, \"port\": $MOBILE_PORT }" > "$H/mobile.json"
  {
    echo "$PASS"
    [ -n "$TZ_ARG" ] && echo "TZ=$TZ_ARG"
  } | grep . > "$ROOT/daemon.env" || true

  # Claude: the stub by default; the real one only when asked.
  if [ -z "$REAL_CLAUDE" ]; then
    cat > "$BIN/claude" <<EOF
#!/bin/sh
# QA stub: never runs the real Claude.
{ echo "=== \$(date +%T) STUB pid \$\$ cwd \$(pwd)"; for a in "\$@"; do printf 'ARG: %s\n' "\$a"; done; } | /usr/bin/tee -a $(q "$ROOT/claude-stub.log") >> $(q "$ROOT/claude-launches.log")
echo "QA stub: no Claude in this run" >&2
exit 1
EOF
  else
    cat > "$BIN/claude" <<EOF
#!/bin/bash
# The real claude, for real claude -p runs only: logs each launch, then runs it with the real HOME.
LOG=$(q "$ROOT/claude-launches.log")
{
  echo "=== \$(date +%T) REAL pid \$\$ cwd \$(pwd)"
  printf 'ARG: %s\n' "\$@"
  echo "ENV CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD=\${CLAUDE_CODE_ADDITIONAL_DIRECTORIES_CLAUDE_MD-unset} MOONLET_SOCK=\${MOONLET_SOCK-unset} MOONLET_HOME=\${MOONLET_HOME-unset} TZ=\${TZ-unset} TOKEN_SET=\${MOONLET_TEAMMATE_TOKEN:+yes} TERMINAL=\${MOONLET_TERMINAL-unset}"
  prev=""
  for a in "\$@"; do
    if [ "\$prev" = "--settings" ]; then echo "SETTINGS_JSON: \$a"; fi
    prev="\$a"
  done
} >> "\$LOG"
export HOME=$(q "$HOME")
exec $(q "$REAL_CLAUDE") "\$@" --setting-sources project,local --strict-mcp-config
EOF
    say "WARNING: real claude on PATH. claude -p writes transcripts to the real ~/.claude/projects and costs money."
  fi
  chmod +x "$BIN/claude"
  # The daemon finds agents on its login shell's PATH: put the bin folder first there too.
  for f in .zprofile .zshrc .profile; do echo "export PATH=$(q "$BIN"):\$PATH" > "$UH/$f"; done

  cat > "$ROOT/env.sh" <<EOF
# Source this to drive the run: rpc.mjs, wd.mjs, phone.mjs and seed.mjs read these.
export QA_ROOT=$(q "$ROOT") QA_H=$(q "$H") QA_UH=$(q "$UH") QA_HOME=$(q "$H") QA_SOCK=$(q "$H/run/d.sock")
export QA_WT=$(q "$WT") QA_E=$(q "$E") QA_NODE=$(q "$NODE") QA_REPO=$(q "$REPO") QA_BIN=$(q "$BIN") QA_REAL_CLAUDE=$QA_REAL_CLAUDE
export WD_PORT=$WD_PORT QA_VITE_PORT=$VITE_PORT QA_PHONE_PORT=$PHONE_PORT QA_LISTENER_PORT=$LISTENER_PORT
EOF
  printf '#!/bin/bash\n. %s/env.sh\nexec %s %s/rpc.mjs "$@"\n' "$(q "$ROOT")" "$(q "$NODE")" "$(q "$QA")" > "$ROOT/r"
  chmod +x "$ROOT/r"
  say "run folder $ROOT"

  # --- builds
  local nodedir; nodedir=$(dirname "$NODE")
  BRIDGE=$WT/target/qa-bridge/target/release/qa-phone-bridge
  say_free "before the $([ $BUILD = 1 ] && echo builds || echo start)"
  if [ $BUILD = 1 ]; then
    build() {
      local name=$1; shift
      say "build: $name"
      # sh saves its pid, then becomes the build: down stops a build that outlived up.
      (cd "$WT" && QA_ROOT="$ROOT" PATH="$nodedir:$PATH" /bin/sh -c 'echo $$ > "$0"; exec "$@"' "$ROOT/pids/build.pid" "$@") > "$ROOT/logs/build-$name.log" 2>&1
      local s=$?; rm -f "$ROOT/pids/build.pid"; echo "$name $s" >> "$ROOT/build-status.txt"
      say_free "after build $name"
      [ $s = 0 ] || fail "build $name exited $s (logs/build-$name.log)"
    }
    build pnpm-install pnpm install --frozen-lockfile
    record_output e2e
    build e2e pnpm e2e:build
    if [ "$PHONES" -gt 0 ]; then
      local b=$WT/target/qa-bridge
      record_output qa-bridge
      mkdir -p "$b/src"
      cp "$QA/bridge/main.rs" "$b/src/main.rs"
      cp "$WT/Cargo.lock" "$b/Cargo.lock"
      # The checkout's path as a TOML basic string: backslash and double quote escaped.
      local wt_toml=${WT//\\/\\\\}; wt_toml=${wt_toml//\"/\\\"}
      cat > "$b/Cargo.toml" <<EOF
# Made by scripts/qa-env/qa-env.sh: the phone bridge, on this checkout's crates.
[package]
name = "qa-phone-bridge"
version = "0.0.0"
edition = "2024"
publish = false

[workspace]

[dependencies]
moonlet-link = { path = "$wt_toml/crates/moonlet-link" }
moonlet-proto = { path = "$wt_toml/crates/moonlet-proto" }
anyhow = "1"
base64 = "0.22.1"
serde_json = { version = "1", features = ["preserve_order"] }
tokio = { version = "1", features = ["full"] }
EOF
      build bridge cargo build --release --manifest-path "$b/Cargo.toml" --target-dir "$b/target"
    fi
    if [ -n "$COMPARE" ]; then
      local c=$WT/target/qa-compare sha
      sha=$(git -C "$WT" rev-parse --verify "$COMPARE^{commit}") || fail "--compare $COMPARE: no such commit"
      record_output qa-compare
      rm -rf "$c/src" && mkdir -p "$c/src" "$ROOT/compare"
      git -C "$WT" archive "$sha" | tar -x -C "$c/src" || fail "git archive $sha"
      build compare cargo build -p moonletd --manifest-path "$c/src/Cargo.toml" --target-dir "$c/target"
      cp "$c/target/debug/moonletd" "$ROOT/compare/moonletd"
      echo "$sha" > "$ROOT/compare/commit"
      say "compare: $ROOT/compare/moonletd from $sha"
    fi
  fi

  # --- listener
  env -i HOME="$UH" PATH=/usr/bin:/bin nohup /usr/bin/python3 "$QA/listener.py" "$LISTENER_PORT" "$ROOT/logs/listener.log" > "$ROOT/logs/listener.out" 2>&1 &
  echo $! > "$ROOT/pids/listener.pid"
  for i in $(seq 40); do port_busy "$LISTENER_PORT" && break; sleep 0.25; done
  port_busy "$LISTENER_PORT" || fail "the listener did not start (logs/listener.out)"
  touch "$ROOT/logs/listener.log"
  echo "$LISTENER_PORT" >> "$ROOT/ports.txt"
  say "listener: pid $(cat "$ROOT/pids/listener.pid"), 127.0.0.1:$LISTENER_PORT"

  if [ "$DAEMON" = 1 ]; then
    [ -x "$E/moonletd" ] || fail "no $E/moonletd: build first (pnpm e2e:build) or drop --no-build"
    start_daemon "$E/moonletd"
    if [ -n "$SEED" ]; then
      (. "$ROOT/env.sh" && "$NODE" "$QA/seed.mjs" "$SEED") | tee "$ROOT/logs/seed.log"
      [ "${PIPESTATUS[0]}" = 0 ] || fail "seed (logs/seed.log)"
    fi
  fi

  # --- desktop app
  if [ $APP = 1 ]; then
    if ! grep -q 'activate_ignoring_other_apps(false)' "$WT/apps/desktop/src-tauri/src/lib.rs" 2>/dev/null; then
      say "app: NOT STARTED. $WT has no X12 background fix (d3ae627bc, PR #810), so its e2e app would come to the front."
      APP=0
    else
      [ -x "$E/moonlet-app" ] || fail "no $E/moonlet-app: build first"
      port_busy "$WD_PORT" && fail "port $WD_PORT busy"
      [ -S "$H/run/d.sock" ] || fail "no scratch daemon socket"
      env -i HOME="$UH" PATH=/usr/bin:/bin:/usr/sbin:/sbin nohup /bin/bash "$QA/desktop/front-watch.sh" "$ROOT" "$WD_PORT" > /dev/null 2>&1 &
      echo $! > "$ROOT/pids/front-watch.pid"
      claude_gate app
      base_env
      env -i "${ENVV[@]}" MOONLET_TRACKER_BASE=http://127.0.0.1:9 MOONLET_TRASH_DIR="$ROOT/trash" MOONLET_DOWNLOAD_DIR="$ROOT/downloads" \
        TAURI_WEBDRIVER_PORT="$WD_PORT" MOONLET_LOG=info nohup "$E/moonlet-app" >> "$ROOT/logs/app.log" 2>&1 &
      # The app's start time goes first: the watcher and guard.mjs signal a pid only while it has it
      # (a pid is used again after the app exits), and they read app.pid to find the app.
      ps -o lstart= -p $! > "$ROOT/pids/app.start"
      echo $! > "$ROOT/pids/app.pid"
      for i in $(seq 60); do curl -s -m 1 "http://127.0.0.1:$WD_PORT/status" > /dev/null 2>&1 && break; sleep 0.5; done
      curl -s -m 2 "http://127.0.0.1:$WD_PORT/status" > /dev/null || fail "the app's WebDriver did not answer (logs/app.log)"
      [ -f "$ROOT/STOPPED" ] && fail "the watcher stopped the app: it came to the front (logs/front.log)"
      echo "$WD_PORT" >> "$ROOT/ports.txt"
      say "app: pid $(cat "$ROOT/pids/app.pid"), WebDriver 127.0.0.1:$WD_PORT"
      (. "$ROOT/env.sh" && cd "$QA/desktop" && "$NODE" stubtest.mjs) || fail "desktop opener stub test"
      (. "$ROOT/env.sh" && cd "$QA/desktop" && "$NODE" guard.mjs up) || fail "the app has focus"
    fi
  fi

  # --- phones
  if [ "$PHONES" -gt 0 ]; then
    [ -x "$BRIDGE" ] || fail "no phone bridge $BRIDGE: drop --no-build"
    [ -f "$WT/apps/mobile/node_modules/vite/bin/vite.js" ] || fail "no Vite in $WT/apps/mobile: run pnpm install"
    # Only node goes to the background (not a `cd && …` list), so its pid is the one saved.
    (cd "$WT/apps/mobile" || exit 1
      env -i HOME="$UH" PATH="$nodedir:/usr/bin:/bin" TMPDIR="$ROOT/tmp" \
        nohup "$NODE" node_modules/vite/bin/vite.js --port "$VITE_PORT" --strictPort --host 127.0.0.1 >> "$ROOT/logs/vite.log" 2>&1 &
      echo $! > "$ROOT/pids/vite.pid") || fail "no $WT/apps/mobile"
    for i in $(seq 60); do [ "$(curl -s -m 1 -o /dev/null -w '%{http_code}' "http://127.0.0.1:$VITE_PORT/")" = 200 ] && break; sleep 0.5; done
    [ "$(curl -s -m 2 -o /dev/null -w '%{http_code}' "http://127.0.0.1:$VITE_PORT/")" = 200 ] || fail "Vite did not answer (logs/vite.log)"
    echo "$VITE_PORT" >> "$ROOT/ports.txt"
    say "vite: pid $(cat "$ROOT/pids/vite.pid"), 127.0.0.1:$VITE_PORT"
    env -i HOME="$UH" PATH="$nodedir:/usr/bin:/bin" TMPDIR="$ROOT/tmp" PLAYWRIGHT_BROWSERS_PATH="$browsers" \
      QA_ROOT="$ROOT" QA_UH="$UH" QA_REPO="$REPO" QA_BRIDGE="$BRIDGE" QA_VITE_PORT="$VITE_PORT" QA_PHONE_PORT="$PHONE_PORT" \
      nohup "$NODE" "$QA/phone/phone-server.mjs" >> "$ROOT/logs/phone-server.log" 2>&1 &
    echo $! > "$ROOT/pids/phone-server.pid"
    for i in $(seq 120); do grep -q 'phone server on' "$ROOT/logs/phone-server.log" && break; sleep 0.5; done
    grep -q 'phone server on' "$ROOT/logs/phone-server.log" || fail "the phone server did not start (logs/phone-server.log)"
    echo "$PHONE_PORT" >> "$ROOT/ports.txt"
    say "phone server: pid $(cat "$ROOT/pids/phone-server.pid"), 127.0.0.1:$PHONE_PORT"

    rpc mobile.set_enabled '{"enabled":true}' > "$ROOT/logs/mobile-on.json" || fail "mobile.set_enabled"
    for i in $(seq 20); do
      MOBILE_ADDR=$(rpc mobile.status | json 'v.listening.join(" ")')
      [ -n "$MOBILE_ADDR" ] && break; sleep 0.5
    done
    [ -n "$MOBILE_ADDR" ] || fail "the phone listener did not start"
    for p in $MOBILE_ADDR; do case $p in 127.0.0.1:*) ;; *) fail "the phone listener is not on 127.0.0.1 only: $MOBILE_ADDR" ;; esac; done
    echo "export QA_MOBILE_ADDR=$MOBILE_ADDR" >> "$ROOT/env.sh"
    echo "${MOBILE_ADDR##*:}" >> "$ROOT/ports.txt"
    say "phone listener: $MOBILE_ADDR"
    : > "$ROOT/phones.txt"
    for n in $(seq "$PHONES"); do
      url=$(rpc mobile.pair_start | json 'v.url') || fail "mobile.pair_start"
      dev=$( (. "$ROOT/env.sh" && "$NODE" "$QA/phone/phone.mjs" pair "p$n" "$url") | json 'v.dev') || fail "pairing p$n (shots/p$n-*.png)"
      echo "p$n $dev" >> "$ROOT/phones.txt"
    done
    for i in $(seq 40); do
      n=$(rpc mobile.status | json 'v.devices.filter(d => d.connected).length')
      [ "$n" = "$PHONES" ] && break; sleep 0.5
    done
    [ "$n" = "$PHONES" ] || fail "mobile.status shows $n of $PHONES phones connected"
    say "phones: $PHONES paired and connected ($(tr '\n' ' ' < "$ROOT/phones.txt"))"
    for n in $(seq "$PHONES"); do (. "$ROOT/env.sh" && "$NODE" "$QA/phone/phone.mjs" stubtest "p$n") || fail "p$n opener stub test"; done
  fi

  checks || fail "checks"
  echo "up: done at $(date '+%F %T')" > "$ROOT/up.status"
  summary
  [ $BUILD = 0 ] || say_free "at the end of up"
}

# The value of environment variable $1 in raw `ps eww` text on stdin: after " NAME=" up to
# the next " OTHER=" token, or the end. A value can hold spaces (a run folder's name), so
# ps eww text is never split on them; the other checks of it are substring tests, as ours is.
env_value() {
  awk -v n="$1" '{ k = index($0 " ", " " n "="); if (!k) exit 1; v = substr($0, k + length(n) + 2); if (match(v, / [A-Za-z_][A-Za-z0-9_]*=/)) v = substr(v, 1, RSTART - 1); print v }'
}

# The checks up prints: each pid's environment, the listeners, the Claude stub
# and the worktree.
checks() {
  local f name pid raw line all="" bad=0 v got dpath="" apath="" var
  echo "--- ps eww (HOME, MOONLET_HOME, MOONLET_SOCK, PATH)"
  for f in "$ROOT"/pids/*.pid; do
    [ -f "$f" ] || continue
    name=$(basename "$f" .pid); pid=$(cat "$f")
    all="$all $pid $(descendants "$pid" | tr '\n' ' ')"
    raw=$(ps eww -o command= -p "$pid" 2>/dev/null)
    line=""
    for var in HOME MOONLET_HOME MOONLET_SOCK PATH; do v=$(printf '%s' "$raw" | env_value "$var") && line="$line$var=$v "; done
    ours "$pid" || { echo "  $name $pid: NOT this run's"; bad=1; continue; }
    echo "  $name $pid: ${line:-(a platform binary: ps shows no environment; its command names the run folder)}"
    [ "$name" = daemon ] && dpath=$(printf '%s' "$raw" | env_value PATH)
    [ "$name" = app ] && apath=$(printf '%s' "$raw" | env_value PATH)
    case $name in
      daemon | app)
        if ! ours_moonlet "$pid"; then echo "    not this run's MOONLET_HOME"; bad=1; fi
        case " $raw " in *" MOONLET_SOCK=$H/run/d.sock "*) ;; *) echo "    not this run's socket"; bad=1 ;; esac
        case " $raw " in *" PATH=$BIN:"*) ;; *) echo "    PATH does not start with $BIN"; bad=1 ;; esac
        ;;
    esac
  done
  echo "--- listeners (lsof)"
  lsof -nP -a -iTCP -sTCP:LISTEN -p "$(echo $all | tr ' ' ',')" 2>/dev/null | awk 'NR > 1 { print "  " $1, $2, $9 }' | sort -u | tee "$ROOT/logs/listeners.txt"
  if awk '{ print $3 }' "$ROOT/logs/listeners.txt" | grep -v '^127\.0\.0\.1:' | grep -q .; then echo "  a listener is not on 127.0.0.1"; bad=1; fi
  echo "--- claude"
  got=$(login_claude)
  echo "  the daemon's login shell finds: $got"
  [ "$got" = "$BIN/claude" ] || { echo "  expected $BIN/claude"; bad=1; }
  if [ "$QA_REAL_CLAUDE" = 0 ]; then
    v=$(env -i PATH=/usr/bin:/bin "$BIN/claude" --version 2>&1); got=$?
    echo "  stub: exit $got, \"$v\""
    [ "$got" = 1 ] && [ "$v" = "QA stub: no Claude in this run" ] || bad=1
    v=$(grep -c '^=== .* REAL ' "$ROOT/claude-launches.log")
    echo "  claude-launches.log: $(grep -c '^=== ' "$ROOT/claude-launches.log") launches, $v real"
    [ "$v" = 0 ] || bad=1
  fi
  if [ -n "${dpath:-}" ] && [ -n "${apath:-}" ]; then
    [ "$dpath" = "$apath" ] && echo "  the daemon and the app have the same PATH" || { echo "  the daemon's and the app's PATH differ"; bad=1; }
  fi
  echo "--- worktree $WT"
  v=$(git -C "$WT" status --porcelain)
  echo "  $(git -C "$WT" rev-parse --short HEAD) $(git -C "$WT" branch --show-current 2>/dev/null || true): ${v:+NOT }clean"
  [ -z "$v" ] || echo "$v" | sed 's/^/    /'
  return $bad
}

summary() {
  echo "--- running"
  echo "  run folder  $ROOT (env: . $ROOT/env.sh; rpc: $ROOT/r call <method> [json])"
  echo "  MOONLET_HOME $H   HOME $UH"
  echo "  socket      $H/run/d.sock"
  echo "  claude      $BIN/claude"
  for f in "$ROOT"/pids/*.pid; do [ -f "$f" ] && printf '  %-12s pid %s\n' "$(basename "$f" .pid)" "$(cat "$f")"; done
  echo "  ports       listener $LISTENER_PORT$( [ -f "$ROOT/pids/app.pid" ] && echo ", WebDriver $WD_PORT")$( [ -f "$ROOT/pids/vite.pid" ] && echo ", Vite $VITE_PORT, phone server $PHONE_PORT, phones ${MOBILE_ADDR:-}")"
  [ -f "$ROOT/ids.sh" ] && echo "  ids         $(tr '\n' ' ' < "$ROOT/ids.sh")"
  [ -f "$ROOT/compare/moonletd" ] && echo "  compare     $ROOT/compare/moonletd ($(cat "$ROOT/compare/commit"))"
  echo "  status: $0 status --root $ROOT"
  echo "  down:   $0 down --root $ROOT [--keep-build | --purge]"
}

cmd_status() {
  local f name pid p
  load_root
  echo "run folder $ROOT ($WT$([ -d "$WT" ] && echo " at $(git -C "$WT" rev-parse --short HEAD)" || echo ", which is gone"))"
  # up's result: done, FAILED (and why), or a pid that is gone with no result.
  local st; st=$(cat "$ROOT/up.status" 2>/dev/null || echo "up: no result recorded")
  case $st in "up: running, pid "*)
    p=${st#up: running, pid }
    up_pid > /dev/null || st="up: stopped part way, with no result (pid ${p%%[ ,]*} is gone)" ;;
  esac
  echo "  $st"
  for f in "$ROOT"/pids/*.pid; do
    [ -f "$f" ] || continue
    name=$(basename "$f" .pid); pid=$(cat "$f")
    if ! kill -0 "$pid" 2>/dev/null; then printf '  %-12s %s gone\n' "$name" "$pid"
    elif ours "$pid"; then printf '  %-12s %s running\n' "$name" "$pid"
    else printf '  %-12s %s NOT this run'"'"'s\n' "$name" "$pid"; fi
  done
  [ -f "$ROOT/STOPPED" ] && echo "  the watcher stopped the app: $(cat "$ROOT/STOPPED" 2>/dev/null)"
  if daemon_up; then
    echo "  socket $H/run/d.sock"
    echo "  phones $(rpc mobile.status | json '({enabled: v.enabled, listening: v.listening, devices: v.devices.map(d => d.name + (d.connected ? " connected" : " offline"))})')"
  fi
  [ -f "$ROOT/pids/app.pid" ] && echo "  WebDriver $(curl -s -m 2 "http://127.0.0.1:$WD_PORT/status" || echo 'no answer')"
  [ -f "$ROOT/logs/listener.log" ] && echo "  listener $QA_LISTENER_PORT: $(wc -l < "$ROOT/logs/listener.log" | tr -d ' ') requests"
  for name in $BUILD_OUTPUT; do
    [ "$(fate "$name")" = remove ] && echo "  down removes the build output $WT/target/$name ($(size_of "$WT/target/$name"))"
  done
  echo "  down: $0 down --root $ROOT [--keep-build | --purge]"
}

cmd_down() {
  local id ids ok st p busy="" v f incomplete="" left="" waits=""
  [ $KEEP_BUILD = 0 ] || [ $PURGE = 0 ] || die "--keep-build cannot go with --purge: the record of the build output is in the run folder"
  load_root
  # 0. An up that still runs, so that it starts nothing more, and a build of it.
  p=$(up_pid) && kill "$p" && say "up: stopped $p"
  stop_pid build
  # 1. Phones: revoke each, then phone access off.
  if daemon_up; then
    # An empty list is an answer; a failed mobile.status is not, and revokes nothing.
    if ids=$(rpc_value 'v.devices.map(d => d.id).join(" ")' mobile.status); then
      for id in $ids; do
        if ok=$(rpc_value 'v' mobile.revoke "{\"id\":\"$id\"}"); then
          [ "$ok" = true ] && say "phone $id: revoked" || { say "phone $id: revoke answered $ok"; incomplete=1; }
        else
          say "phone $id: revoke failed: $ok"; incomplete=1
        fi
      done
    else
      say "phones: could not list the paired devices (mobile.status): $ids"; incomplete=1
    fi
    if st=$(rpc_value '({enabled: v.enabled, devices: v.devices})' mobile.set_enabled '{"enabled":false}'); then
      say "phone access: $st"
    else
      say "phone access: could not be turned off (mobile.set_enabled): $st"; incomplete=1
    fi
  else
    say "daemon not running: no phones to revoke"
  fi
  # 2. The phone server and its children (bridges, WebKit), then Vite.
  stop_pid phone-server
  stop_pid vite
  # 3. The app: its WebDriver session, the app, the front-app watcher.
  if [ -f "$ROOT/wd-session.txt" ] && [ -f "$ROOT/pids/app.pid" ]; then
    curl -s -m 2 -X DELETE "http://127.0.0.1:$WD_PORT/session/$(cat "$ROOT/wd-session.txt")" > /dev/null || true
  fi
  stop_pid app ours_moonlet
  touch "$ROOT/front-watch.stop"
  stop_pid front-watch
  # 4. The daemon, only if it has this run's MOONLET_HOME. 5. The listener.
  stop_daemon
  stop_pid listener
  # Checks: the ports are free, the worktree is clean.
  # The ports this run listened on (ports.txt).
  for p in $(cat "$ROOT/ports.txt" 2>/dev/null); do
    port_busy "$p" && busy="$busy $p"
  done
  [ -z "$busy" ] && say "ports free" || { say "ports still busy:$busy (not this run's processes)"; incomplete=1; }
  v=$(leftovers); left=$v
  if [ -z "$v" ]; then say "no process left with HOME=$UH"; else
    say "still running with HOME=$UH:"
    for p in $v; do say "  pid $p: $(ps -o command= -p "$p" 2>/dev/null | cut -c1-200)"; done
    incomplete=1
  fi
  if [ -d "$WT" ]; then v=$(git -C "$WT" status --porcelain); say "worktree $WT: ${v:+NOT }clean"; fi
  remove_output "$left" || { incomplete=1; waits=1; }
  if [ $PURGE = 1 ]; then
    [ -z "$(leftovers)" ] || die "not purging $ROOT: processes still run with its HOME"
    [ -z "$waits" ] || die "down: incomplete, see above. Not purging $ROOT: it has the record of the build output"
    if rm -rf "$ROOT"; then say "removed $ROOT"; else say "could not remove $ROOT: it remains"; incomplete=1; fi
  else
    say "kept $ROOT for review (--purge removes it)"
  fi
  [ -z "$incomplete" ] || die "down: incomplete, see above"
}

cmd_restart_daemon() {
  local bin
  load_root
  [ -f "$ROOT/pids/app.pid" ] && die "the app is running and would start its own daemon: down first, or up --no-app"
  claude_gate daemon
  # Before the running daemon is stopped: a replacement that cannot start would leave none.
  bin=$(resolve "${DAEMON_BIN:-$E/moonletd}")
  { [ -f "$bin" ] && [ -x "$bin" ]; } || die "the daemon to start, $bin, is not an executable: the running one is left alone"
  stop_daemon
  start_daemon "$bin"
}

case $CMD in
  up) cmd_up ;;
  status) cmd_status ;;
  down) cmd_down ;;
  restart-daemon) cmd_restart_daemon ;;
  check-claude) load_root; claude_gate "a manual launch" ;;
  check) load_root; QA_REAL_CLAUDE=${QA_REAL_CLAUDE:-0}; checks ;;
  -h | --help | help) usage ;;
  *) usage >&2; exit 2 ;;
esac
