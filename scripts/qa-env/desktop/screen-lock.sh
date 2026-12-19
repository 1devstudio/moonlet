#!/bin/bash
# screen-lock.sh: reads `ioreg -n Root -d1 -a` on stdin and prints whether the screen
# is locked: true (CGSSessionScreenIsLocked is <true/>), false (it is <false/> or
# absent, as when unlocked), or ? (no console user in the input, as when ioreg failed).
/usr/bin/awk '
  /<key>IOConsoleUsers<\/key>/ { users = 1 }
  want { if (/<true\/>/) locked = 1; want = 0 }
  /<key>CGSSessionScreenIsLocked<\/key>/ { want = 1 }
  END { print (!users ? "?" : locked ? "true" : "false") }
'
