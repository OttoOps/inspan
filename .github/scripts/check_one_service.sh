#!/usr/bin/env bash
set -euo pipefail

fail() {
  echo "::error::$*"
  exit 1
}

case "$(uname -s)" in
  Linux)
    [ ! -e "$HOME/.config/systemd/user/t3-codemode.service" ] || fail "t3-codemode.service is still installed"
    if systemctl --user cat t3-codemode.service >/dev/null 2>&1; then
      fail "systemd still knows t3-codemode.service"
    fi
    systemctl --user is-active --quiet inspan.service || fail "inspan.service is not running"
    running="$(systemctl --user list-units --type=service --state=running --no-legend --plain 'inspan*' 't3-codemode*' | awk '{print $1}')"
    [ "$running" = inspan.service ] || fail "running services: ${running:-none}, expected only inspan.service"
    ;;
  Darwin)
    uid="$(id -u)"
    [ ! -e "$HOME/Library/LaunchAgents/com.ottoops.t3-codemode.plist" ] || fail "the com.ottoops.t3-codemode agent is still installed"
    if launchctl print "gui/$uid/com.ottoops.t3-codemode" >/dev/null 2>&1; then
      fail "launchd still has com.ottoops.t3-codemode loaded"
    fi
    launchctl print "gui/$uid/com.ottoops.inspan" | grep -q 'state = running' || fail "com.ottoops.inspan is not running"
    ;;
  *) fail "unsupported OS $(uname -s)" ;;
esac

if [ ! -f "$HOME/.local/bin/inspan" ] || [ -L "$HOME/.local/bin/inspan" ]; then
  fail "$HOME/.local/bin/inspan is not the binary"
fi
[ "$(readlink "$HOME/.local/bin/t3cm")" = inspan ] || fail "$HOME/.local/bin/t3cm does not link to inspan"
if [ "$(uname -s)" = Linux ]; then
  listeners="$(ss -Hltn 'sport = :47731' | wc -l | tr -d ' ')"
else
  listeners="$(lsof -nP -iTCP:47731 -sTCP:LISTEN -t 2>/dev/null | sort -u | wc -l | tr -d ' ')"
fi
[ "$listeners" = 1 ] || fail "$listeners listeners on port 47731, expected 1"
echo "One service runs: inspan."
