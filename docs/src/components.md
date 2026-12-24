# Components & updates

Open **Settings → Components & updates**. Check the host and service user at
the top, especially when you opened the board from another machine. Changes
apply to that installation.

**Check all** asks each project for its latest stable release. The three
results are independent. If one fails, its row keeps the last successful
version and time and shows the failure. Check again before acting on a failed
check or one more than an hour old. Opening this page reads the saved results
and inspects the installation. It never installs a component.

| Row | What to look for | What to do |
| --- | --- | --- |
| Inspan | Installed executable and running service | Finish a pending restart if they differ. Otherwise review the offered release. |
| Sidepull | Installed worker, running worker and version required by this Inspan | Let Inspan prepare its matching worker. Use **Manage local models** for model selection or repair. |
| Drawbar | Installed version and which commands on the service's search path use it | Review an optional installation or update. A shell on the same machine can have a different search path. |

**Settings → Runtime → Check for updates** controls service release checks
for all three projects. The service checks on startup and at roughly
55-minute intervals. The release relay can prompt earlier Inspan checks.
Switching off **Listen for new releases** leaves the periodic checks on.
Turning off checks suspends automatic installs. See the
[update settings](config.md#updates) for environment overrides.

## Choose an Inspan release

1. Select **Review update**. Read the version and host name.
2. Leave **Restart window starts** empty to begin now, or choose a start in
   the next 24 hours. The field uses your browser's time zone.
3. Select **Update Inspan to** the displayed version. The service downloads
   and prepares that version now. A newer publication cannot replace the
   release you selected.

Inspan waits for accepted calls to finish before switching. The restart
window lasts one hour from the chosen start. If it expires first, choose
another time. **Cancel update** works until the switch begins. An in-flight
download or preparation can finish before the updater releases its lock.
Refresh the view to see the outcome if the browser disconnects.

This path needs a managed service, a fixed board port and a GitHub CLI
that can verify the release workflow and tag. If the installed executable is
missing, check the installation on the host before restarting the service.
Use the [header offer](board.md#updates) for the separate **Update now**
flow. [Inspan automatic updates](board.md#automatic-updates) have their own
setting under Runtime.

## Why Sidepull can be newer than the required version

Inspan ships a specific Sidepull client and pins the matching workers.
A new upstream version appears under **Published** while compatibility is
being reviewed. Even workers with the same protocol number can render
different prompts or require new calibration. An Inspan update can leave
**Required** unchanged.

**Required** is the release of the server you selected. The `python` server
and builds without the linked provider stay on Sidepull 0.6.1, because
Sidepull stopped shipping a Python server after 0.9.0. A newer release under
**Published** is then for the linked server only. To leave the Python server,
set [`decisions.unridden.server`](config.md#installing-sidepull) to
`"linked"` on a build that has the linked provider. Use **Repair runtime** if
Settings then says the runtime isn't ready.

With an active model selected, the updater asks the verified new Inspan
binary to prepare the matching runtime beside the existing one. It checks
the selected model, server, platform and worker files, reuses compatible
weights and checks for changes before switching. If the installed worker's
files differ from the pinned ones, it builds a new runtime instead of reusing
that one. An incompatible model or
missing artifact stops the update. With no active model it skips this step.
Going back to an older release that has no such step skips it too. Repair
the runtime there if Local doesn't start. An older release that does have it
can still ask you to finish its check before you update again.

- **Local was running.** The new worker must answer a local test decision.
  A failed check restores the previous runtime and Inspan executable.
  Stopping Local before it answers leaves the check for its next start, and
  so does another worker that still holds the installation. Keep `inspan.old`
  until that check succeeds or you update Inspan again.
- **Local was stopped.** It stays stopped. The first requested start checks
  the new worker. If the check fails, only Local goes back to its previous
  runtime. Inspan stays on the new release, and **Decisions & provider** says
  whether to start Local again or choose **Repair runtime**. Finish the check
  before changing models. If you changed `decisions.unridden.server` first and
  the staged worker can't serve the new server, Inspan names the value to
  restore before you start Local. Removing all Local files explicitly discards
  the pending worker check.
- **You update Inspan again before Local starts.** The update goes ahead from
  the board, `inspan update` or automatic updates. It replaces the worker that
  was never checked and keeps the runtime that last answered, however many
  updates pass before you start Local. If the update fails or you cancel it,
  the earlier check still waits. While a check is running, another update waits
  or asks you to try again. An update that starts during a Local install asks
  you to wait for the install or cancel it. Local can't start while the update
  switches releases.
- **The update has ended.** Both runtimes stay on disk until the check is
  decided. After a successful, cancelled or failed update, Inspan deletes the
  one it no longer uses. A runtime that a running worker may use stays until
  Inspan next stops its worker or starts.
- **The update skipped Local.** Updaters before v1.10.0, the install script
  and a manually replaced host can't prepare the worker. The new Inspan does
  it when its service starts, as the next section describes.
- **Local already needs repair.** The worker's files changed and failed the
  check at its last start, or the selected server can't use the runtime. Open
  **Decisions & provider** and choose **Repair runtime**. A newer upstream
  publication alone is no reason to repair.

### After an update that skipped Local

If the installed runtime belongs to another release, the service prepares the
matching one in the background as soon as it starts. The board works in the
meantime, but Local is unavailable. **Decisions & provider** shows the
download, and the Sidepull row here says what Local waits for. The model files
don't change.

- **Local was running when Inspan was replaced.** The new worker starts once it
  is ready and must answer a local test decision.
- **Local was stopped.** It stays stopped, and the first requested start checks
  the new worker.
- **There is no local installation or no active model.** Nothing is downloaded.
- **The download fails.** Inspan tries again after a minute, then less often, up
  to an hour apart. **Start** in Settings tries at once. A retry resumes the
  download.
- **You cancel it.** Inspan waits until you start Local or the service restarts.
- **The new worker fails its check.** Inspan restores the previous install
  record and keeps the old runtime. Start Local or restart the service to check
  again, or choose **Repair runtime**.
- **Another Inspan update or inspan service is using Local.** The preparation
  waits for it to finish.

The old runtime stays on disk until the new worker answers. It can't run under
the new Inspan, and Inspan can't bring back the previous executable, because
the older updater has already deleted it. To go back, install the earlier
release yourself. If Local doesn't start there, choose **Repair runtime**.

## Choose whether to use Drawbar

Drawbar is optional. Detecting it gives Inspan no permission to update it.
The row reports which of `git`, `cargo`, `browser-lane` and `boat` resolve to
the installed Drawbar for this service. An external installation, an older
updater without the required checks or an interrupted update needs attention
on the host. A published release can lack support for a verified install
plan. In that case the review stops before installation.

For a first install, choose **Review Drawbar installation**. Inspan checks
the checksum and signed release identity before requesting a plan from
Drawbar. Review the proposed changes to user tools, configuration and
services. For an existing installation choose **Review Drawbar update**.
The update preserves existing routing and permissions.

Select **Request host approval** and confirm on the named host. Linux
requires a graphical session with Zenity, and macOS uses a system dialog.
Cancel if you did not request the change. The review expires in ten minutes.
A changed installation or stale plan requires another review. A browser
request alone cannot approve changes. A host without a working desktop
prompt can still use Drawbar directly.

**Allow automatic Drawbar updates** needs its own host approval. It applies
to the recognized installation while release checks are on. Changing the
installation outside Inspan can invalidate this permission. You can turn
it off separately. Enabling automatic updates for Inspan leaves this choice
alone.

If Drawbar reports an interrupted update, run
`~/.local/opt/drawbar/drawbar update` on the host. If the new version was
installed but its health check failed, run
`~/.local/opt/drawbar/drawbar doctor`. These paths work even when a shim is
unavailable. Check the installed version before retrying.
