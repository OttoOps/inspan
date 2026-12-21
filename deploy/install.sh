#!/usr/bin/env bash
set -euo pipefail

REPO=OttoOps/inspan
RELEASES="${INSPAN_RELEASES_URL:-${T3CM_RELEASES_URL:-https://github.com/$REPO/releases}}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]:-.}")" && pwd)"
CRATE="$(dirname "$HERE")"
BIN_DIR="$HOME/.local/bin"
BIN=inspan
SHIM=t3cm
UNIT=inspan.service
LEGACY_UNIT=t3-codemode.service
UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
LABEL=com.ottoops.inspan
LEGACY_LABEL=com.ottoops.t3-codemode
AGENT_DIR="$HOME/Library/LaunchAgents"
MAC_LOGS="$HOME/Library/Logs/inspan"
MCP_NAME=inspan
LEGACY_MCP_NAME=t3cm
MCP_BIN="$BIN_DIR/$BIN"
PORT=47731
MCP_URL=http://127.0.0.1:$PORT/mcp
# shellcheck disable=SC2016
MCP_ADD=(claude mcp add --transport http --scope user "$MCP_NAME" "$MCP_URL" --header 'X-T3-Thread: ${T3CODE_THREAD_ID}' --header 'X-T3-Config-Dir: ${CLAUDE_CONFIG_DIR:-}')
T3_HOME="${T3CODE_HOME:-$HOME/.t3}"
ANTIGRAVITY_DIR="$T3_HOME/userdata/providers/antigravity"
ANTIGRAVITY_CAVEAT="Note: adding $MCP_NAME to Antigravity's mcp_config.json stops T3 Code from using Antigravity as its system text-generation model (for titles and similar tasks). Antigravity agent threads still work; select another system model in T3 Code if you use Antigravity there."

usage() {
  cat <<EOF
usage: $0 [--version vX.Y.Z] [--target TRIPLE] [--files-only] [--workflow | --no-workflow]
       $0 --archive FILE --sums SHA256SUMS [--files-only] [--workflow | --no-workflow]
       $0 --from-source [--files-only] [--workflow | --no-workflow]
       $0 --uninstall [--files-only]

Installs inspan to ~/.local/bin, with a t3cm link to it for one release, and
its user service (a systemd user unit on Linux, a launchd agent on macOS),
replacing the t3-codemode service an older release installed. Then it
registers the MCP server with Claude Code, Codex and any T3 Antigravity profiles. By default it downloads the latest release from $REPO and checks
it against the release's SHA256SUMS, and with gh signed in, its build
provenance too. Then it asks whether to use the Inspan workflow, and on yes runs
inspan skills install, which writes the release's workflow skills and applies
their setup steps. Skills that npx skills or a copy by hand installed are
replaced (inspan skills install --take-over) unless you say no. A rerun brings
skills inspan installed to the new release without asking.

  --version vX.Y.Z   install that release instead of the latest
  --target TRIPLE    release build to fetch (default: musl on Linux, Apple silicon on a Mac)
  --archive, --sums  install a release archive already on disk, checked against SHA256SUMS
  --from-source      build this checkout with cargo instead
  --files-only       install or remove the files without touching systemd or launchd
  --workflow         install, take over or update the workflow skills without asking (the default with no terminal)
  --no-workflow      leave the workflow skills alone
  --uninstall        stop and remove the service, the binaries and the MCP entries; keep the store and the skills
EOF
}

die() {
  echo "install.sh: $*" >&2
  exit 1
}

case "$(uname -s)" in
  Linux) OS=linux ;;
  Darwin) OS=macos ;;
  *) die "unsupported OS $(uname -s); on Windows run deploy/install.ps1" ;;
esac

MODE=release VERSION="" TARGET="" ARCHIVE="" SUMS="" FILES_ONLY="" WORKFLOW=""
set_workflow() { if [ -n "$WORKFLOW" ] && [ "$WORKFLOW" != "$1" ]; then die "--workflow and --no-workflow cannot be combined"; fi; WORKFLOW="$1"; }
need() { if [ "$#" -lt 2 ] || [ -z "$2" ]; then die "$1 needs a value"; fi; }
set_mode() { if [ "$MODE" != release ] && [ "$MODE" != "$1" ]; then die "--from-source and --uninstall cannot be combined"; fi; MODE="$1"; }
while [ "$#" -gt 0 ]; do
  case "$1" in
    --version) need "$@"; VERSION="$2"; shift 2 ;;
    --target) need "$@"; TARGET="$2"; shift 2 ;;
    --archive) need "$@"; ARCHIVE="$2"; shift 2 ;;
    --sums) need "$@"; SUMS="$2"; shift 2 ;;
    --from-source) set_mode source; shift ;;
    --uninstall) set_mode uninstall; shift ;;
    --files-only) FILES_ONLY=1; shift ;;
    --workflow) set_workflow yes; shift ;;
    --no-workflow) set_workflow no; shift ;;
    -h | --help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
  esac
done
if [ -n "$ARCHIVE$SUMS" ]; then
  if [ -z "$ARCHIVE" ] || [ -z "$SUMS" ]; then die "--archive and --sums go together"; fi
  if [ "$MODE" != release ] || [ -n "$VERSION$TARGET" ]; then die "--archive cannot be combined with --version, --target, --from-source or --uninstall"; fi
fi
if [ "$MODE" != release ] && [ -n "$VERSION$TARGET" ]; then
  die "--version and --target pick a release; they do not apply to --from-source or --uninstall"
fi
if [ "$MODE" = uninstall ] && [ -n "$WORKFLOW" ]; then
  die "--workflow and --no-workflow do not apply to --uninstall"
fi

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

detect_target() {
  local arch
  case "$(uname -m)" in
    x86_64 | amd64) arch=x86_64 ;;
    aarch64 | arm64) arch=aarch64 ;;
    *) die "no release build for $(uname -m); use --from-source" ;;
  esac
  case "$OS" in
    linux) echo "$arch-unknown-linux-musl" ;;
    macos)
      if [ "$arch" = x86_64 ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null)" != 1 ]; then
        die "no release build for Intel Macs; use --from-source"
      fi
      echo aarch64-apple-darwin
      ;;
  esac
}

fetch() {
  curl -fsSL --proto-redir "=${RELEASES%%:*}" -o "$2" "$1" || die "download failed: $1"
}

latest_tag() {
  local url
  url="$(curl -fsSLI --proto-redir "=${RELEASES%%:*}" -o /dev/null -w '%{url_effective}' "$RELEASES/latest")" \
    || die "could not reach $RELEASES/latest"
  case "${url##*/}" in
    v[0-9]*) echo "${url##*/}" ;;
    *) die "no published release at $RELEASES yet; use --from-source" ;;
  esac
}

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    shasum -a 256 "$1" | awk '{print $1}'
  fi
}

verify_sum() {
  local name want got
  name="$(basename "$1")"
  want="$(awk -v n="$name" '{ f = $2; sub(/^\*/, "", f) } f == n { print $1; exit }' "$2")"
  [ -n "$want" ] || die "$name is not listed in $2"
  got="$(sha256 "$1")"
  [ "$got" = "$want" ] || die "checksum mismatch for $name: SHA256SUMS says $want, the file is $got"
  echo "Checksum OK: $name"
}

verify_provenance() {
  if ! command -v gh >/dev/null 2>&1 || ! gh auth status >/dev/null 2>&1; then
    echo "gh is missing or not signed in; skipped the provenance check (gh attestation verify)."
    return
  fi
  if ! err="$(gh attestation verify "$1" -R "$REPO" 2>&1 >/dev/null)"; then
    case "$err" in
      *'unknown command "attestation"'*)
        echo "gh has no attestation command (it came in gh 2.49.0); skipped the provenance check. Upgrade gh to check it."
        return
        ;;
    esac
    die "gh attestation verify failed for $(basename "$1"): $err"
  fi
  echo "Provenance OK: $(basename "$1") has a build attestation from $REPO"
}

has_user_systemd() {
  command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1
}

plist_value() {
  case "$1" in
    *[\&\<\>\|\\]*) die "the path $1 has a character the launchd plist cannot carry (& < > | \\)" ;;
  esac
}

render_plist() {
  plist_value "$HOME"
  sed -e "s|@BIN@|$BIN_DIR/$BIN|g" -e "s|@LOGS@|$MAC_LOGS|g" -e "s|@HOME@|$HOME|g" "$1" >"$2"
  plutil -lint "$2" >/dev/null || die "the rendered plist $2 does not lint"
  chmod 0644 "$2"
}

launchd_loaded() {
  launchctl print "gui/$(id -u)/${1:-$LABEL}" >/dev/null 2>&1
}

launchd_unload() {
  local label="${1:-$LABEL}" i
  launchctl bootout "gui/$(id -u)/$label" 2>/dev/null || true
  for i in $(seq 50); do
    launchd_loaded "$label" || return 0
    sleep 0.2
  done
  die "launchd still has $label loaded after bootout (tried $i times)"
}

legacy_agent_path() {
  launchctl print "gui/$(id -u)/$LEGACY_LABEL" 2>/dev/null | awk '/^[[:space:]]*path = / { sub(/^[[:space:]]*path = /, ""); print; exit }'
}

check_legacy_service() {
  [ -z "$FILES_ONLY" ] || return 0
  local plist="$AGENT_DIR/$LEGACY_LABEL.plist" loaded_from
  case "$OS" in
    linux)
      [ -e "$UNIT_DIR/$LEGACY_UNIT" ] || return 0
      if [ -d "$UNIT_DIR/$LEGACY_UNIT.d" ] && [ -e "$UNIT_DIR/$UNIT.d" ]; then
        die "both $UNIT_DIR/$LEGACY_UNIT.d and $UNIT_DIR/$UNIT.d exist; merge them into $UNIT.d, remove the old one, then run the install again"
      fi
      ;;
    macos)
      launchd_loaded "$LEGACY_LABEL" || return 0
      loaded_from="$(legacy_agent_path)"
      if [ ! -r "$plist" ] || [ -z "$loaded_from" ] || ! [ "$loaded_from" -ef "$plist" ]; then
        die "the $LEGACY_LABEL agent loads from ${loaded_from:-a plist launchctl did not name}, not $plist, so it could not be put back if the move failed; nothing changed. Move its plist there, then run the install again"
      fi
      ;;
  esac
}

stop_legacy_service() {
  LEGACY_STOPPED=""
  case "$OS" in
    linux)
      [ -e "$UNIT_DIR/$LEGACY_UNIT" ] || return 0
      if [ -n "$FILES_ONLY" ]; then
        echo "The old $LEGACY_UNIT is still installed; replace it with: systemctl --user disable --now $LEGACY_UNIT && rm '$UNIT_DIR/$LEGACY_UNIT' && systemctl --user daemon-reload && systemctl --user enable --now $UNIT"
        return 0
      fi
      if ! has_user_systemd; then
        echo "No systemd user session here, so $LEGACY_UNIT and its overrides stay as they are; run the install again where systemd runs to move them to $UNIT."
        return 0
      fi
      systemctl --user disable "$LEGACY_UNIT" 2>/dev/null || true
      if systemctl --user cat "$LEGACY_UNIT" >/dev/null 2>&1; then
        systemctl --user stop "$LEGACY_UNIT" || die "could not stop $LEGACY_UNIT; nothing changed, run the install again"
      fi
      ;;
    macos)
      [ -e "$AGENT_DIR/$LEGACY_LABEL.plist" ] || launchd_loaded "$LEGACY_LABEL" || return 0
      if [ -n "$FILES_ONLY" ]; then
        # shellcheck disable=SC2016
        printf 'The old %s agent is still installed; remove it with: launchctl bootout gui/$(id -u)/%s; rm %q\n' "$LEGACY_LABEL" "$LEGACY_LABEL" "$AGENT_DIR/$LEGACY_LABEL.plist"
        return 0
      fi
      launchd_unload "$LEGACY_LABEL"
      ;;
  esac
  LEGACY_STOPPED=1
}

drop_legacy_service() {
  [ -n "${LEGACY_STOPPED:-}" ] || return 0
  case "$OS" in
    linux)
      rm -f "$UNIT_DIR/$LEGACY_UNIT"
      if has_user_systemd; then
        systemctl --user daemon-reload
      fi
      echo "Removed $LEGACY_UNIT; $UNIT replaces it."
      ;;
    macos)
      rm -f "$AGENT_DIR/$LEGACY_LABEL.plist"
      echo "Removed the $LEGACY_LABEL agent; $LABEL replaces it."
      ;;
  esac
}

keep_binaries() {
  [ -z "$FILES_ONLY" ] || return 0
  local name
  mkdir -p "$WORK/keep"
  for name in "$BIN" "$SHIM"; do
    if [ -e "$BIN_DIR/$name" ] || [ -L "$BIN_DIR/$name" ]; then
      cp -Pp "$BIN_DIR/$name" "$WORK/keep/$name"
    fi
  done
}

env_file_port() {
  local pattern file value port=""
  while IFS= read -r pattern; do
    while IFS= read -r file; do
      [ -r "$file" ] || continue
      value="$(sed -nE "s/^[[:space:]]*$1[[:space:]]*=[[:space:]]*[\"']?([0-9]+).*/\\1/p" "$file" | tail -n 1)"
      port="${value:-$port}"
    done < <(compgen -G "${pattern% (ignore_errors=*)}" | LC_ALL=C sort)
  done < <(systemctl --user show -p EnvironmentFiles --value "$UNIT" 2>/dev/null || true)
  echo "$port"
}

service_port() {
  local port="" shown name
  if [ "$OS" = linux ]; then
    shown="$(systemctl --user show -p ExecStart --value "$UNIT" 2>/dev/null || true)"
    port="$(printf '%s\n' "$shown" | sed -nE 's/.*argv\[\]=[^;]*--port[= ]+([0-9]+).*/\1/p')"
    if [ -z "$port" ]; then
      shown="$(systemctl --user show -p Environment --value "$UNIT" 2>/dev/null || true)"
      for name in INSPAN_PORT T3CM_PORT; do
        port="$(env_file_port "$name")"
        [ -n "$port" ] || port="$(printf ' %s\n' "$shown" | sed -nE "s/.*[[:space:]]\"?$name=([0-9]+).*/\\1/p")"
        [ -z "$port" ] || break
      done
    fi
  fi
  port="${port##*$'\n'}"
  echo "${port:-$PORT}"
}

new_service_answers() {
  [ -n "${LEGACY_STOPPED:-}" ] || return 0
  local want port end=$((SECONDS + 45))
  want="$("$BIN_DIR/$BIN" --version | awk '{print $2}')"
  port="$(service_port)"
  while [ "$SECONDS" -lt "$end" ]; do
    case "$(curl -fsS --max-time 2 "http://127.0.0.1:$port/healthz" 2>/dev/null || true)" in
      *"\"version\":\"$want\""*) return 0 ;;
    esac
    sleep 1
  done
  echo "$UNIT did not answer as inspan $want on 127.0.0.1:$port within 45 seconds." >&2
  return 1
}

move_drop_ins() {
  local old="$UNIT_DIR/$LEGACY_UNIT.d" new="$UNIT_DIR/$UNIT.d" conf
  [ -n "${LEGACY_STOPPED:-}" ] && [ -d "$old" ] || return 0
  mkdir -p "$WORK/drop-in" && cp -Rp "$old/." "$WORK/drop-in/" && mv "$old" "$new" || return 1
  DROP_IN_MOVED=1
  for conf in "$new"/*.conf; do
    [ -f "$conf" ] || continue
    cp -p "$conf" "$conf.new" \
      && sed -E \
        -e 's#^([[:space:]]*ExecStart=[[:space:]@:+!-]*)"([^"]*/\.local/bin/)t3cm"#\1"\2inspan"#' \
        -e "s#^([[:space:]]*ExecStart=[[:space:]@:+!-]*)'([^']*/\\.local/bin/)t3cm'#\\1'\\2inspan'#" \
        -e 's#^([[:space:]]*ExecStart=[[:space:]@:+!-]*[^[:space:]"'"'"']*/\.local/bin/)t3cm([[:space:]]|$)#\1inspan\2#' \
        "$conf" > "$conf.new" \
      && mv -f "$conf.new" "$conf" || return 1
  done
}

restore_drop_ins() {
  [ -n "${DROP_IN_MOVED:-}" ] || return 0
  mv "$UNIT_DIR/$UNIT.d" "$WORK/failed-drop-in" && mv "$WORK/drop-in" "$UNIT_DIR/$LEGACY_UNIT.d"
}

keep_service_file() {
  [ -n "${LEGACY_STOPPED:-}" ] || return 0
  if [ -e "$1" ] || [ -L "$1" ]; then
    cp -Pp "$1" "$WORK/prior-service-file" || return 1
  fi
}

restore_service_file() {
  if [ -e "$WORK/prior-service-file" ] || [ -L "$WORK/prior-service-file" ]; then
    mv -f "$WORK/prior-service-file" "$1"
  else
    rm -f "$1"
  fi
}

place_new_files() {
  mv -f "$BIN_DIR/$BIN.new" "$BIN_DIR/$BIN" && install_shim || return 1
  case "$OS" in
    linux) mkdir -p "$UNIT_DIR" && keep_service_file "$UNIT_DIR/$UNIT" && SERVICE_FILE_PLACED=1 && mv -f "$WORK/$UNIT" "$UNIT_DIR/$UNIT" && move_drop_ins ;;
    macos) mkdir -p "$AGENT_DIR" "$MAC_LOGS" && keep_service_file "$AGENT_DIR/$LABEL.plist" && SERVICE_FILE_PLACED=1 && mv -f "$WORK/$LABEL.plist" "$AGENT_DIR/$LABEL.plist" ;;
  esac
}

revive_legacy_service() {
  [ -n "${LEGACY_STOPPED:-}" ] || return 0
  local name
  case "$OS" in
    linux)
      if [ -n "${SERVICE_FILE_PLACED:-}" ]; then
        systemctl --user disable --now "$UNIT" 2>/dev/null || true
        restore_service_file "$UNIT_DIR/$UNIT" || true
      fi
      restore_drop_ins || true
      systemctl --user daemon-reload || true
      ;;
    macos)
      if [ -n "${SERVICE_FILE_PLACED:-}" ]; then
        (launchd_unload "$LABEL") || true
        restore_service_file "$AGENT_DIR/$LABEL.plist" || true
      fi
      ;;
  esac
  for name in "$BIN" "$SHIM"; do
    if [ -e "$WORK/keep/$name" ] || [ -L "$WORK/keep/$name" ]; then
      mv -f "$WORK/keep/$name" "$BIN_DIR/$name" || true
    else
      rm -f "$BIN_DIR/$name" || true
    fi
  done
  case "$OS" in
    linux) systemctl --user enable --now "$LEGACY_UNIT" || true ;;
    macos)
      launchctl enable "gui/$(id -u)/$LEGACY_LABEL" || true
      launchctl bootstrap "gui/$(id -u)" "$AGENT_DIR/$LEGACY_LABEL.plist" || true
      ;;
  esac
  echo "Put the old service and binary back; it runs as before." >&2
}

install_shim() {
  if [ -L "$BIN_DIR/$SHIM" ] && [ "$(readlink "$BIN_DIR/$SHIM")" = "$BIN" ]; then
    return 0
  fi
  ln -sfn "$BIN" "$BIN_DIR/$SHIM.new" && mv -f "$BIN_DIR/$SHIM.new" "$BIN_DIR/$SHIM"
}

has_antigravity_helper() {
  [ -x "$BIN_DIR/$BIN" ] && "$BIN_DIR/$BIN" antigravity-mcp --help >/dev/null 2>&1
}

json_tool() {
  if command -v python3 >/dev/null 2>&1; then
    if [ "$OS" != macos ] || [ "$(command -v python3)" != "/usr/bin/python3" ] || xcode-select -p >/dev/null 2>&1; then
      echo python3
      return
    fi
  fi
  if command -v jq >/dev/null 2>&1; then
    echo jq
    return
  fi
  echo ""
}

edit_antigravity_json() {
  local tool="$1" action="$2" path="$3" bin_path="$4"
  if [ "$tool" = python3 ]; then
    python3 - "$action" "$path" "$MCP_NAME" "$bin_path" "$LEGACY_MCP_NAME" <<'PY'
import json, os, stat, sys

action, path, name, bin_path, legacy = sys.argv[1:6]
want = {
    "command": bin_path,
    "args": ["stdio"],
    "tools": {
        "search": {"eager": True},
        "execute": {"eager": True},
    },
}

def is_ours(entry):
    if not isinstance(entry, dict):
        return False
    cmd = entry.get("command")
    args = entry.get("args")
    if not isinstance(cmd, str) or not isinstance(args, list) or not args or args[0] != "stdio":
        return False
    base = cmd.replace("\\", "/").rsplit("/", 1)[-1]
    return any(base == n or base.lower() == n + ".exe" for n in (name, legacy))

mode = None
raw = ""
if os.path.exists(path):
    mode = stat.S_IMODE(os.stat(path).st_mode)
    with open(path, "r", encoding="utf-8-sig") as f:
        raw = f.read()
elif action == "remove":
    sys.exit(10)

if not raw.strip():
    if action == "remove":
        sys.exit(10)
    doc = {}
else:
    try:
        doc = json.loads(raw)
    except Exception as e:
        print(f"not valid JSON: {e}", file=sys.stderr)
        sys.exit(1)
    if not isinstance(doc, dict):
        print("top level must be a JSON object", file=sys.stderr)
        sys.exit(1)

servers = doc.get("mcpServers")
if servers is None:
    if action == "remove":
        sys.exit(10)
    servers = {}
    doc["mcpServers"] = servers
elif not isinstance(servers, dict):
    print("mcpServers is not a JSON object", file=sys.stderr)
    sys.exit(1)

if action == "add":
    moved = legacy != name and legacy in servers and is_ours(servers[legacy])
    if moved:
        old = servers.pop(legacy)
        servers.setdefault(name, old)
    if name in servers:
        entry = servers[name]
        if not is_ours(entry):
            sys.exit(11)
        tools = entry.get("tools")
        if tools is None:
            tools = {}
            entry["tools"] = tools
        elif not isinstance(tools, dict):
            print(f"mcpServers.{name}.tools is not a JSON object", file=sys.stderr)
            sys.exit(1)
        changed = moved
        for tname in ("search", "execute"):
            tcfg = tools.get(tname)
            if tcfg is None:
                tools[tname] = {"eager": True}
                changed = True
            elif not isinstance(tcfg, dict):
                print(f"mcpServers.{name}.tools.{tname} is not a JSON object", file=sys.stderr)
                sys.exit(1)
            elif tcfg.get("eager") is not True:
                tcfg["eager"] = True
                changed = True
        if not changed:
            sys.exit(10)
    else:
        servers[name] = want
elif action == "remove":
    owned = [n for n in (name, legacy) if n in servers and is_ours(servers[n])]
    if not owned:
        sys.exit(10)
    for n in owned:
        del servers[n]
else:
    print(f"unknown action: {action}", file=sys.stderr)
    sys.exit(1)

import tempfile
real = os.path.realpath(path)
parent = os.path.dirname(real) or "."
text = json.dumps(doc, indent=2) + "\n"
tmp = None
try:
    fd, tmp = tempfile.mkstemp(prefix=".inspan-tmp.", dir=parent)
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        f.write(text)
    if mode is not None:
        os.chmod(tmp, mode)
    os.replace(tmp, real)
except Exception as e:
    if tmp is not None:
        try:
            os.unlink(tmp)
        except OSError:
            pass
    print(f"cannot write {real}: {e}", file=sys.stderr)
    sys.exit(2 if action == "remove" else 1)
sys.exit(0)
PY
    return $?
  fi

  local src="$path" tmp="" dir="" write_err=1
  if [ "$action" = remove ]; then
    write_err=2
  fi
  if [ ! -e "$path" ] || [ ! -s "$path" ] || [ -z "$(tr -d '[:space:]' <"$path")" ]; then
    if [ "$action" = remove ]; then
      return 10
    fi
    src="$WORK/empty.json"
    printf '{}\n' >"$src"
  fi
  if ! jq -se 'length == 1 and (.[0] | type) == "object" and (.[0].mcpServers == null or (.[0].mcpServers | type) == "object")' "$src" >/dev/null 2>&1; then
    echo "not a single JSON object with an object mcpServers" >&2
    return 1
  fi
  dir="$(dirname "$path")"
  local ours
  # shellcheck disable=SC2016
  ours='def ours($n): .mcpServers[$n] as $e
    | ($e | type) == "object"
    and ($e.command | type) == "string"
    and (($e.command | gsub("\\\\"; "/") | split("/") | last) as $b
      | any($name, $legacy; . as $x | $b == $x or ($b | ascii_downcase) == ($x + ".exe")))
    and ($e.args | type) == "array" and ($e.args[0] == "stdio");'
  if [ "$action" = add ]; then
    local moved=0
    if [ "$MCP_NAME" != "$LEGACY_MCP_NAME" ] && jq -se --arg name "$MCP_NAME" --arg legacy "$LEGACY_MCP_NAME" "$ours"' .[0] | (.mcpServers | type) == "object" and ours($legacy)' "$src" >/dev/null 2>&1; then
      moved=1
      jq --arg name "$MCP_NAME" --arg legacy "$LEGACY_MCP_NAME" \
        '.mcpServers[$name] = (.mcpServers[$name] // .mcpServers[$legacy]) | del(.mcpServers[$legacy])' \
        "$src" >"$WORK/agy-moved.json" || return "$write_err"
      src="$WORK/agy-moved.json"
    fi
    if jq -se --arg name "$MCP_NAME" '(.[0].mcpServers | type) == "object" and (.[0].mcpServers | has($name))' "$src" >/dev/null 2>&1; then
      if ! jq -se --arg name "$MCP_NAME" --arg legacy "$LEGACY_MCP_NAME" "$ours"' .[0] | ours($name)' "$src" >/dev/null 2>&1; then
        return 11
      fi
      if ! jq -se --arg name "$MCP_NAME" '
        .[0].mcpServers[$name] as $e
        | ($e.tools == null or (($e.tools | type) == "object"
          and ($e.tools.search == null or ($e.tools.search | type) == "object")
          and ($e.tools.execute == null or ($e.tools.execute | type) == "object")))
      ' "$src" >/dev/null 2>&1; then
        echo "mcpServers.$MCP_NAME.tools is not a JSON object" >&2
        return 1
      fi
      if [ "$moved" = 0 ] && jq -se --arg name "$MCP_NAME" '
        .[0].mcpServers[$name].tools.search.eager == true
        and .[0].mcpServers[$name].tools.execute.eager == true
      ' "$src" >/dev/null 2>&1; then
        return 10
      fi
      tmp="$(mktemp "$dir/.inspan-tmp.XXXXXX")" || return "$write_err"
      jq --arg name "$MCP_NAME" '
        .mcpServers[$name].tools = ((.mcpServers[$name].tools // {})
          | .search = ((.search // {}) + {eager: true})
          | .execute = ((.execute // {}) + {eager: true}))
      ' "$src" >"$tmp" || { rm -f "$tmp"; return "$write_err"; }
    else
      tmp="$(mktemp "$dir/.inspan-tmp.XXXXXX")" || return "$write_err"
      jq --arg name "$MCP_NAME" --arg bin "$bin_path" \
        '.mcpServers = ((.mcpServers // {}) + {($name): {command: $bin, args: ["stdio"], tools: {search: {eager: true}, execute: {eager: true}}}})' \
        "$src" >"$tmp" || { rm -f "$tmp"; return "$write_err"; }
    fi
  elif [ "$action" = remove ]; then
    if ! jq -se --arg name "$MCP_NAME" --arg legacy "$LEGACY_MCP_NAME" "$ours"'
      .[0] | (.mcpServers | type) == "object" and (ours($name) or ours($legacy))
    ' "$src" >/dev/null 2>&1; then
      return 10
    fi
    tmp="$(mktemp "$dir/.inspan-tmp.XXXXXX")" || return "$write_err"
    jq --arg name "$MCP_NAME" --arg legacy "$LEGACY_MCP_NAME" "$ours"'
      reduce ($name, $legacy) as $n (.; if ours($n) then del(.mcpServers[$n]) else . end)
    ' "$src" >"$tmp" || { rm -f "$tmp"; return "$write_err"; }
  else
    return 1
  fi
  if [ -e "$path" ]; then
    local mode=""
    if mode="$(stat -L -c '%a' "$path" 2>/dev/null)" && [ -n "$mode" ]; then
      chmod "$mode" "$tmp" || { rm -f "$tmp"; return "$write_err"; }
    elif mode="$(stat -L -f '%OLp' "$path" 2>/dev/null)" && [ -n "$mode" ]; then
      chmod "$mode" "$tmp" || { rm -f "$tmp"; return "$write_err"; }
    else
      rm -f "$tmp"
      return "$write_err"
    fi
  fi
  mv -f "$tmp" "$path" || { rm -f "$tmp"; return "$write_err"; }
}

register_antigravity_mcp() {
  [ -d "$ANTIGRAVITY_DIR" ] || return 0
  if has_antigravity_helper; then
    "$BIN_DIR/$BIN" antigravity-mcp --bin "$MCP_BIN"
    return
  fi
  local tool profile cfg rc wrote=0
  tool="$(json_tool)"
  for profile in "$ANTIGRAVITY_DIR"/*/; do
    if [ ! -d "$profile" ] || [ ! -d "${profile}config" ]; then
      continue
    fi
    cfg="${profile}config/mcp_config.json"
    if [ -z "$tool" ]; then
      echo "Neither python3 nor jq is on PATH; add $MCP_NAME stdio to $cfg yourself (see Getting started)."
      continue
    fi
    rc=0
    edit_antigravity_json "$tool" add "$cfg" "$MCP_BIN" || rc=$?
    case "$rc" in
      0)
        echo "Registered $MCP_NAME for Antigravity in $cfg"
        wrote=1
        ;;
      10) ;;
      11)
        echo "Antigravity already has an incompatible MCP server named $MCP_NAME in $cfg; left as is."
        ;;
      *)
        echo "Warning: could not update Antigravity MCP config at $cfg; left as is." >&2
        ;;
    esac
  done
  if [ "$wrote" = 1 ]; then
    echo "$ANTIGRAVITY_CAVEAT"
  fi
}

unregister_antigravity_mcp() {
  [ -d "$ANTIGRAVITY_DIR" ] || return 0
  if has_antigravity_helper; then
    "$BIN_DIR/$BIN" antigravity-mcp --remove
    return $?
  fi
  local tool profile cfg rc failed=0
  tool="$(json_tool)"
  for profile in "$ANTIGRAVITY_DIR"/*/; do
    if [ ! -d "$profile" ] || [ ! -d "${profile}config" ]; then
      continue
    fi
    cfg="${profile}config/mcp_config.json"
    [ -e "$cfg" ] || continue
    if [ -z "$tool" ]; then
      echo "Neither python3 nor jq is on PATH; remove $MCP_NAME from mcpServers in $cfg yourself."
      continue
    fi
    rc=0
    edit_antigravity_json "$tool" remove "$cfg" "$BIN_DIR/$BIN" || rc=$?
    case "$rc" in
      0) echo "Removed $MCP_NAME for Antigravity from $cfg" ;;
      10) ;;
      2)
        echo "Warning: could not update Antigravity MCP config at $cfg; left as is." >&2
        failed=2
        ;;
      *) echo "Warning: could not update Antigravity MCP config at $cfg; left as is." >&2 ;;
    esac
  done
  return "$failed"
}

register_mcp() {
  if "$BIN_DIR/$BIN" mcp-update --help >/dev/null 2>&1; then
    "$BIN_DIR/$BIN" mcp-update
  else
    MCP_NAME=$LEGACY_MCP_NAME
    MCP_ADD[7]=$MCP_NAME
    MCP_BIN="$BIN_DIR/$SHIM"
  fi
  if ! command -v claude >/dev/null 2>&1; then
    echo "claude is not on PATH; register the MCP server yourself:"
    printf '  %q' "${MCP_ADD[@]}"
    echo
  elif claude mcp get "$MCP_NAME" >/dev/null 2>&1; then
    echo "Claude Code already has an MCP server named $MCP_NAME; left as is."
  else
    "${MCP_ADD[@]}"
  fi
  register_antigravity_mcp
}

skills_state() {
  "$BIN_DIR/$BIN" skills status --json 2>/dev/null || true
}

ask() {
  local answer
  if [ ! -t 0 ]; then
    echo "$1 Yes: there is no terminal to ask on (--no-workflow says no)."
    return 0
  fi
  read -r -p "$1 [Y/n] " answer || answer=""
  case "$answer" in
    [nN]*) return 1 ;;
    *) return 0 ;;
  esac
}

install_workflow() {
  local state question
  local -a cmd
  state="$(skills_state)"
  case "$state" in
    *'"installed": "'*) cmd=(update) ;;
    *'"foreign": {'*)
      cmd=(install --take-over)
      question="npx skills or a copy by hand installed the Inspan workflow skills here. Replace them with this release's, and have inspan keep them current?"
      ;;
    *)
      cmd=(install)
      question="Use the Inspan workflow?"
      ;;
  esac
  case "$WORKFLOW:${cmd[0]}" in
    no:*)
      echo "Left the Inspan workflow skills alone; to have inspan manage them, run: inspan skills ${cmd[*]}"
      return
      ;;
    yes:*) ;;
    :update) echo "inspan installed the Inspan workflow skills here, so this install brings them to its release (--no-workflow skips that)." ;;
    *)
      if ! ask "$question"; then
        echo "Left the Inspan workflow skills alone; to have inspan manage them, run: inspan skills ${cmd[*]}"
        return
      fi
      ;;
  esac
  if ! "$BIN_DIR/$BIN" skills "${cmd[@]}"; then
    SKILLS_FAILED=1
  fi
}

wire_github_app() {
  if "$BIN_DIR/$BIN" github-app setup --help >/dev/null 2>&1; then
    "$BIN_DIR/$BIN" github-app setup --if-configured \
      || echo "Agents' gh and git still use your own GitHub login; fix what inspan printed, then run: inspan github-app setup" >&2
  fi
}

unwire_github_app() {
  if [ -x "$BIN_DIR/$BIN" ] && "$BIN_DIR/$BIN" github-app setup --help >/dev/null 2>&1; then
    "$BIN_DIR/$BIN" github-app setup --remove \
      || echo "Could not undo the GitHub App wiring; run: inspan github-app setup --remove" >&2
  fi
}

install_files() {
  local bin="$1" svc="$2"
  check_legacy_service
  case "$OS" in
    linux) install -m 0644 "$svc/$UNIT" "$WORK/$UNIT" ;;
    macos) render_plist "$svc/$LABEL.plist" "$WORK/$LABEL.plist" ;;
  esac
  mkdir -p "$BIN_DIR"
  install -m 0755 "$bin" "$BIN_DIR/$BIN.new"
  keep_binaries
  stop_legacy_service
  if ! place_new_files; then
    revive_legacy_service
    die "could not put the new files in $BIN_DIR and the service folder"
  fi
  case "$OS" in
    linux)
      if [ -n "$FILES_ONLY" ]; then
        echo "Installed $UNIT_DIR/$UNIT; start it with: systemctl --user daemon-reload && systemctl --user enable --now $UNIT"
      elif has_user_systemd; then
        if ! { systemctl --user daemon-reload && systemctl --user enable "$UNIT" && systemctl --user restart "$UNIT" && new_service_answers; }; then
          revive_legacy_service
          die "could not start $UNIT; see: systemctl --user status $UNIT"
        fi
        drop_legacy_service
      else
        echo "No systemd user session here; installed $UNIT_DIR/$UNIT but did not start it. Run inspan serve yourself."
      fi
      LOGS_HINT="journalctl --user -u inspan"
      ;;
    macos)
      if [ -n "$FILES_ONLY" ]; then
        # shellcheck disable=SC2016
        printf 'Installed %s; start it with: launchctl enable gui/$(id -u)/%s && launchctl bootstrap gui/$(id -u) %q\n' "$AGENT_DIR/$LABEL.plist" "$LABEL" "$AGENT_DIR/$LABEL.plist"
      else
        if launchd_loaded; then
          launchd_unload
        fi
        if ! { launchctl enable "gui/$(id -u)/$LABEL" && launchctl bootstrap "gui/$(id -u)" "$AGENT_DIR/$LABEL.plist" && new_service_answers; }; then
          revive_legacy_service
          die "could not start the $LABEL agent; see: launchctl print gui/$(id -u)/$LABEL"
        fi
        drop_legacy_service
      fi
      LOGS_HINT="$MAC_LOGS/inspan.log"
      ;;
  esac
  install_workflow
  register_mcp
  wire_github_app
  echo "inspan $("$BIN_DIR/$BIN" --version | awk '{print $2}') installed. Check it with: inspan status   Logs: $LOGS_HINT"
  echo "For one release, t3cm runs inspan with a notice; switch your scripts to inspan."
  case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *) echo "$BIN_DIR is not on your PATH; add it to run inspan by name." ;;
  esac
  if [ -n "${SKILLS_FAILED:-}" ]; then
    die "inspan is installed, but its workflow skills are not; fix what inspan skills install printed, then run it again"
  fi
}

install_release() {
  local archive sums name dir tag
  if [ -n "$ARCHIVE" ]; then
    archive="$ARCHIVE" sums="$SUMS"
  else
    if [[ ! "$RELEASES" =~ ^(https://|http://(127\.0\.0\.1|localhost)(:[0-9]+)?(/|$)) ]]; then
      die "INSPAN_RELEASES_URL must be https (plain http only on 127.0.0.1 or localhost): $RELEASES"
    fi
    TARGET="${TARGET:-$(detect_target)}"
    tag="${VERSION:-$(latest_tag)}"
    case "$tag" in v*) ;; *) tag="v$tag" ;; esac
    name="inspan-${tag#v}-$TARGET.tar.gz"
    fetch "$RELEASES/download/$tag/$name" "$WORK/$name"
    fetch "$RELEASES/download/$tag/SHA256SUMS" "$WORK/SHA256SUMS"
    archive="$WORK/$name" sums="$WORK/SHA256SUMS"
  fi
  verify_sum "$archive" "$sums"
  if [ -n "$ARCHIVE" ]; then
    echo "Local archive: provenance not checked; run gh attestation verify $archive -R $REPO for a release download."
  else
    verify_provenance "$archive"
  fi
  name="$(basename "$archive")"
  case "$name" in
    inspan-*.tar.gz) ;;
    *) die "$name is not an inspan release archive (inspan-<version>-<target>.tar.gz)" ;;
  esac
  mkdir "$WORK/x"
  tar -xzf "$archive" -C "$WORK/x"
  dir="$WORK/x/${name%.tar.gz}"
  [ -f "$dir/$BIN" ] || die "$name has no ${name%.tar.gz}/$BIN"
  "$dir/$BIN" --version >/dev/null 2>&1 || die "the $BIN in $name does not run on this machine; is it the right target?"
  install_files "$dir/$BIN" "$dir"
}

install_source() {
  if [ ! -f "$CRATE/Cargo.toml" ] || [ ! -f "$HERE/$UNIT" ]; then die "--from-source runs from an inspan checkout"; fi
  if [ ! -f "$CRATE/web/dist/index.html" ] && ! command -v npm >/dev/null 2>&1; then
    die "--from-source builds the board with npm; install Node 24, or run npm --prefix web ci && npm --prefix web run build first"
  fi
  (cd "$CRATE" && INSPAN_REQUIRE_WEB='' CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-8}" cargo build --profile dist --locked --bin "$BIN")
  install_files "$CRATE/target/dist/$BIN" "$HERE"
}

uninstall_all() {
  local state logs="" store="" dir unit label
  case "$OS" in
    linux)
      for unit in "$UNIT" "$LEGACY_UNIT"; do
        if [ -z "$FILES_ONLY" ] && has_user_systemd; then
          systemctl --user disable "$unit" 2>/dev/null || true
          if systemctl --user cat "$unit" >/dev/null 2>&1; then
            systemctl --user stop "$unit" || die "could not stop $unit; nothing removed, run --uninstall again"
          fi
        fi
        rm -f "$UNIT_DIR/$unit"
      done
      if [ -z "$FILES_ONLY" ] && has_user_systemd; then
        systemctl --user daemon-reload
      fi
      state="${XDG_STATE_HOME:-$HOME/.local/state}"
      ;;
    macos)
      for label in "$LABEL" "$LEGACY_LABEL"; do
        if [ -z "$FILES_ONLY" ] && launchd_loaded "$label"; then
          launchd_unload "$label"
        fi
        rm -f "$AGENT_DIR/$label.plist"
      done
      state="$HOME/Library/Application Support"
      logs="$MAC_LOGS"
      ;;
  esac
  unwire_github_app
  if [ -x "$BIN_DIR/$BIN" ] && "$BIN_DIR/$BIN" codex-mcp-remove --help >/dev/null 2>&1; then
    "$BIN_DIR/$BIN" codex-mcp-remove || die "Codex MCP cleanup failed. Fix the config and retry --uninstall."
  fi
  local agy_rc=0
  unregister_antigravity_mcp || agy_rc=$?
  if [ "$agy_rc" -eq 0 ]; then
    rm -f "$BIN_DIR/$SHIM" "$BIN_DIR/$BIN"
  else
    echo "Kept $BIN_DIR/$BIN because Antigravity MCP cleanup failed; fix permissions and run --uninstall again." >&2
  fi
  if command -v claude >/dev/null 2>&1; then
    claude mcp remove --scope user "$MCP_NAME" >/dev/null 2>&1 || true
    claude mcp remove --scope user "$LEGACY_MCP_NAME" >/dev/null 2>&1 || true
  else
    echo "claude is not on PATH; remove the MCP entry with: claude mcp remove --scope user $MCP_NAME"
  fi
  if [ "$agy_rc" -ne 0 ]; then
    die "Antigravity MCP cleanup did not complete; fix permissions and run --uninstall again."
  fi
  for dir in "$state/inspan" "$state/t3-codemode"; do
    if [ -e "$dir/store.db" ]; then
      store="${store:+$store and }$dir"
    fi
  done
  echo "inspan removed. Its store stays in ${store:-$state/inspan}; delete it to drop memory and links."
  if [ -n "$logs" ]; then
    echo "Its logs stay in $logs."
  fi
}

case "$MODE" in
  release) install_release ;;
  source) install_source ;;
  uninstall) uninstall_all ;;
esac
