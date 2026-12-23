# Troubleshooting

Start with `inspan status`. It prints the running service's `/healthz`, and most
problems show up there:

| Field | Tells you |
|---|---|
| `version`, `uptimeSecs` | Which build is running, and whether it restarted recently |
| `t3` | `connected`, `origin`, `tokenExpiresAt` and `lastError` for the T3 session |
| `tools` | How many T3 tools the catalog holds |
| `watcher` | `lastPass`, `alive` and `intervalSecs` for the workflow watcher |
| `runs` | `running`, `queued` and `max` for sandbox runs, `calls` (tool calls in flight) and `draining` (`true` while a stopping service lets them finish) |
| `store` | The path of `store.db` |
| `upstreams` | One object per configured upstream, with its `state` and `lastError` |

The service logs to:

| OS | Logs | Service state |
|---|---|---|
| Linux | `journalctl --user -u inspan` | `systemctl --user status inspan` |
| macOS | `~/Library/Logs/inspan/inspan.log`, and `launchd.log` beside it for what the service writes to stderr | `launchctl print gui/$(id -u)/com.ottoops.inspan` |
| Windows | `%LOCALAPPDATA%\inspan\logs\inspan.log` | `Get-ScheduledTask inspan \| Get-ScheduledTaskInfo` |

A log file rolls to `inspan.log.1` at start once it passes 10 MB. Set
`RUST_LOG=debug` in the service's environment for more.

## `is inspan serving on 127.0.0.1:47731?`

`inspan status`, `exec` or `search` could not reach the service. The message
goes on with the command that starts the service on your OS and where its logs
are.

- The service-state command in the table above shows whether it runs, and the
  log shows why it stopped. On Windows a stopped task starts again within five
  minutes unless it is disabled; `Enable-ScheduledTask inspan` and
  `Start-ScheduledTask inspan` bring it back now.
- `serve` fails with `binding 127.0.0.1:47731` when something else holds the
  port. Pick another with `--port` or `INSPAN_PORT`, and register the MCP server
  with the same port.
- A service on another port needs `--port` or `INSPAN_PORT` on the CLI too.

## `t3.connected` is false

`t3.lastError` says why:

- `T3 Code is not running here: no readable .../server-runtime.json`: start T3
  Code. If T3 keeps its home somewhere other than `~/.t3`, set `T3CODE_HOME`
  for the service.
- `inspan refuses the T3 Code origin ... from ...`: the origin is plain
  `http://` on a host that is not loopback, so Inspan will not send its T3
  bearer there. Fix the source the message names: unset or correct
  `INSPAN_T3_ORIGIN`, or point T3 Code at a loopback or `https://` origin. See
  [Security model](security.md#t3-sign-in).
- `no t3 binary found; set INSPAN_T3_BIN`: the service could not find the `t3`
  CLI it uses to mint pairing codes. Set `INSPAN_T3_BIN` to its path.
- `` `t3 ...` failed: ``: the `t3` CLI ran and failed. The rest of the message
  is its stderr.
- `T3 is unreachable: ...`: T3 Code is not answering on its origin, or a
  request to it timed out. The service keeps retrying, at least every 15
  seconds, so once T3 answers, `t3.connected` turns true and the board banner
  clears without a restart. This covers T3 Code starting after Inspan, as after
  a reboot, and T3 Code restarting while Inspan runs. Wakes that failed while
  T3 was down stay queued and go out once it is back.

If `lastError` is empty, the service log has the reason: a failed attempt goes
to the log as `T3 not reachable, retrying`. After fixing the cause, run
`inspan auth` to sign in from your shell, with the service's `--state-dir` or
`INSPAN_STATE_DIR` if it uses one, then restart the service. It loads the saved
token from that state directory, or signs in again on its own. See
[T3 sign-in](security.md#t3-sign-in) for the whole flow.

## A tool is missing from the catalog

- **A new T3 tool.** The catalog comes from T3's `tools/list`, refreshed every
  10 minutes. Restart the service to pick it up sooner.
- **An upstream's tools.** Check the upstream's `state` in `inspan status`.
  `backoff` means it failed to connect; `lastError` says why and `retryAt` says
  when it tries again. `needs_auth` means the server wants a login: run the
  command its `lastError` names, and the next call after `retryAt` reconnects.
  With no `retryAt`, the upstream uses a
  [browser sign-in](upstreams.md#browser-sign-in) and reconnects as soon as
  `inspan upstream login <name>` finishes. `cannot renew the sign-in` in
  `lastError` means the sign-in is still good but Inspan couldn't renew it, and the
  rest of the message says why. Usually the provider can't be reached or has
  a problem of its own. It can also be a client secret that Inspan can't read, or a
  state directory it can't write to. Inspan tries again.
  `disabled` means `enabled: false` in the config. A tool
  that `allow` leaves out, or `deny` names, has no catalog entry at all.
- **The client's tool list.** Claude Code and Antigravity load MCP servers at
  session start. A thread opened before you installed or re-registered `inspan`
  keeps its old tool list until a new session starts.

## Antigravity text generation is unavailable

T3 Code checks `<profile>/config/mcp_config.json` before using an Antigravity
profile for system text-generation tasks such as title generation, and disables
that role whenever `mcpServers` is non-empty. Antigravity agent threads still
run as normal. Pick another provider as T3's system model, or remove `inspan`
from `mcpServers` in `~/.t3/userdata/providers/antigravity/<hash>/config/mcp_config.json`
when no other servers remain in that object if you want Antigravity for system
text generation.

## `inspan is busy`

`inspan is busy: N runs are in progress and none finished within M ms; retry
shortly` means other runs held every one of the `maxConcurrentRuns` slots for
`runQueueMs`. It is safe to retry. If it happens often, `runs` in
`inspan status` shows the load; raise `maxConcurrentRuns` only with the memory
math on [Configuration](config.md#sandbox-and-runs) in mind.

## A script is cut off

- `CPU budget exceeded`: the script spent more than `cpuBudgetMs` (2 s) running
  JavaScript. Time waiting on `t3`, `mem` or `wf` calls does not count, so the
  cause is a loop over a large result. Filter earlier, or split the work across
  runs and keep the progress in `vars`.
- `timed out after N ms (timeout_ms)`: the wall clock ran out, usually waiting
  on a slow tool. Pass a larger `timeout_ms`, up to `maxTimeoutMs`.
- `vars` keeps what a script set before a thrown error, but not what it set
  before a CPU or wall kill.

## A call says `target_required` or "not running inside a T3 thread"

`t3` calls reach T3 as the service's own MCP client, so T3 cannot tell which
thread ran the script. The `X-T3-Thread` header tells `inspan` who is calling, for
`mem`, `vars` and `wf`, but T3 never sees it. A T3 tool that defaults to "this
thread" or "this project" therefore needs an explicit target in every script:
pass `allProjects: true`, a `projectId` or a `threadId`.

The one exception is a thread settling itself, which inspan handles without a
target when it knows the caller; see [Settling](board.md#settling). To pin,
unpin or settle the calling thread, call T3's `t3_thread_organize` tool
directly instead, with no `threadId`.

## `... is denied by the inspan deny list`

The tool is on the config's `deny` list, and the host refuses it however the
script calls it. Retrying will not help. Remove it from `deny` if scripts
should reach it.

## The board answers 403

The board answers only on its own host and port: `http://127.0.0.1:<port>/` or
`http://localhost:<port>/`, where `<port>` is `47731` unless you changed it. A proxy, another hostname, or a page on another
origin gets 403. POSTs from your own scripts also need the `X-Inspan-CSRF` token
embedded in the page.

## `inspan update` rolled back

`inspan update` puts the old binary back when the restarted service stops, or does not report the new version on `/healthz` within 45 seconds.
The service log says why the new version did not start. If the release
changed the systemd unit, the message names the saved copy. Install it as the
update printed, then run `inspan update` again. If the rollback fails too, the
error says which step failed; check the service state with the command it
names before you retry. To install a release by hand, download the installer
as [Install](getting-started.md#install) shows and run it for that release:
`bash install.sh --version vX.Y.Z`, or on Windows
`powershell -ExecutionPolicy Bypass -File install.ps1 -Version vX.Y.Z`.

After an update with `--no-restart`, or one that found the service stopped,
nothing was restarted, so there is nothing to roll back. If the new version
misbehaves after you restart the service, run the command the update printed
to go back to `inspan.old`.

`the service runs ..., but this is ...` means you ran a different `inspan` than
the one the service runs. Run the installed one, which the message names.

`another inspan update is running` means a second update started while one was
still going. Let the first one finish, then run it again if you still need to.

`the service is running but nothing answers on 127.0.0.1:<port>` means the
service serves another port, or it is up but not answering. Pass its port with
`--port` (or `INSPAN_PORT`) so the update can check the restart. If the port is
right and the service is stuck, stop it with the command the message names
(`systemctl --user stop inspan.service`, `launchctl kill TERM` on macOS, or
`schtasks /End` on Windows) and run `inspan update` again. The update changed nothing.

`an inspan <version> answers on 127.0.0.1:<port>, but ... is inspan <other>` means
the service runs a different version than the binary on disk, usually after an
update with `--no-restart`. Restart the service with the command the message
names, so it runs the binary on disk, then run the update again. The update
changed nothing.

`the service on 127.0.0.1:<port> still runs inspan <old>` comes from an update
that found Inspan current but the service behind, and could not restart it: you
passed `--no-restart`, or no systemd unit, launchd agent or scheduled task
manages the service. Restart it with the command the message names.

`an inspan <version> answers on 127.0.0.1:<port>, but that listener is not the service`
(or `could not tell whether that listener is the service`) means an unmanaged
Inspan is listening on that port, or `inspan update` could not confirm the service
owns it, so it left the service running. Stop that process, pass the service's
port with `--port` (or `INSPAN_PORT`), or restart the service with the command the
message names.

## The service is slow to stop

`inspan serve` logs each step of its shutdown, so the log shows where a slow
stop spent its time:

| Log line | Step |
| --- | --- |
| `shutdown: signal received` | The service got its stop signal. |
| `shutting down` | It refuses new tool calls from here on. |
| `still serving the board until the tool calls in flight finish` | Tool calls were running when the signal came. |
| `shutdown: tool calls drained` | Those calls finished. |
| `shutdown: closing HTTP connections` | Board streams end and open connections get 20 seconds to close. |
| `shutdown: HTTP server closed` | Every connection closed. |
| `shutdown: upstream shutdown finished` | The service finished its shutdown steps for one MCP server, named by `upstream`. These steps are best effort: an HTTP server that ignored the session close, or a process that outlived its kill, still counts as finished. |
| `shutdown: upstreams finished` | It finished them for every MCP server that was connected when this step began. A server still starting then is not counted. |
| `shutdown: done` | The process exits. |

Each step has a deadline, so a stuck step never holds the service until
systemd kills it. Tool calls get 40 seconds. Connections then get 20 seconds,
and MCP servers get what remains of those 20 seconds, but at least 5 seconds.
The runtime gets 5 seconds after that. When a deadline passes, the service logs
a warning and moves on. The warning says what was still open at that moment:

- `shutdown: tool calls still running at the drain deadline` gives the number
  of calls still running. They can still finish while the service closes
  connections and MCP servers. Any call still running when the service stops
  its runtime is dropped.
- `shutdown: HTTP connections still open at the close deadline` lists the
  `requests` still being handled, as method and route, such as
  `POST /mcp` or `POST /api/pending/{label}/retry`. An empty list means no
  handler was still running: a client either never finished sending its
  request or stopped reading its response.
- `shutdown: upstreams still closing at the deadline` names the MCP servers
  left closing.
- `shutdown: the runtime stop reached its deadline` means stopping the
  remaining tasks took the full 5 seconds, with `ms` the time it took. Some
  task may still have been running: blocking work such as a `git` or `gh`
  process from a flow scan, or a task busy with synchronous work.

## The service's memory nears `MemoryHigh`

The `Memory:` line of `systemctl --user status inspan` counts everything
charged to the unit. That includes the page cache and directory entries that
its `git` and `gh` processes fill as flow scans read your worktrees. The kernel
reclaims that cache when the unit reaches `MemoryHigh`, so a reading near 1G is
not on its own a sign of a leak. The unit's `memory.stat` splits the total:

```bash
cg="/sys/fs/cgroup$(systemctl --user show -p ControlGroup --value inspan.service)"
grep -E '^(anon|file|slab_reclaimable) ' "$cg/memory.stat"
cat "$cg/memory.events" "$cg/memory.swap.current"
```

`anon` is the anonymous memory of every process in the unit: the service, the
`git` and `gh` processes a scan runs, and any MCP server it starts over stdio.
`file` and `slab_reclaimable` are the cache. `anon` that keeps growing over
hours is worth a closer look, and the `RssAnon` line of `/proc/<pid>/status`
for each process that `systemctl --user status inspan` lists shows which one
holds it. The `high` line of `memory.events` counts the times the unit went over
`MemoryHigh` and the kernel reclaimed memory from it, which happens often while
the cache sits at the limit. To see whether that reclaim slows the service,
read `$cg/memory.pressure`: rising `some` and `full` averages mean its
processes are waiting on memory.

The `git` the service runs sets `core.fsmonitor` empty, so its reads start no
`git fsmonitor--daemon`. Any such daemon that `systemctl --user status inspan`
lists under the unit was started by an older release, and it stops when the
service restarts.

## Still stuck

Search the [issues](https://github.com/OttoOps/inspan/issues), and open one
with the `inspan status` output (secrets removed) and the steps that led there.
Report anything that looks like a security problem through the
[security policy](https://github.com/OttoOps/inspan/blob/main/.github/SECURITY.md)
instead.
