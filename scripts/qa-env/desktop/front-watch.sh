#!/bin/bash
# front-watch.sh <run root> <webdriver port>: logs the front app every second. If the
# app this run started (its pid, from pids/app.pid; never matched by name) is ever in
# front, it ends the WebDriver session and kills that pid at once. Stops when
# <run root>/front-watch.stop exists. Each line also says whether the screen is locked
# (locked=true|false|?), so a run on a locked screen shows in the log.
D=$1 PORT=$2 LOCK="$(dirname "$0")/screen-lock.sh"
while [ ! -f "$D/front-watch.stop" ]; do
  F=$(lsappinfo front); NM=$(lsappinfo info -only name "$F" | head -1 | sed 's/ ASN.*//'); PID=$(lsappinfo info -only pid "$F" | grep -o '[0-9]*' | head -1)
  AP=$(cat "$D/pids/app.pid" 2>/dev/null); LK=$(/usr/sbin/ioreg -n Root -d1 -a 2>/dev/null | "$LOCK")
  echo "$(date +%T) front=$NM pid=$PID app=$AP locked=$LK" >> "$D/logs/front.log"
  if [ -n "$AP" ] && [ "$PID" = "$AP" ]; then
    echo "$(date +%T) STOP: e2e app in front" >> "$D/logs/front.log"
    curl -s -m 2 -X DELETE "http://127.0.0.1:$PORT/session/$(cat "$D/wd-session.txt" 2>/dev/null)" >/dev/null; kill "$AP"; touch "$D/STOPPED"
    echo "$(date +%T) killed $AP" >> "$D/logs/front.log"; exit 0
  fi
  sleep 1
done
