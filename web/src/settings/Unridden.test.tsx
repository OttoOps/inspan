import { act, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { ApiError } from "../api/errors";
import type { UnriddenJob } from "../api/generated/UnriddenJob";
import type { UnriddenModel } from "../api/generated/UnriddenModel";
import type { UnriddenQuant } from "../api/generated/UnriddenQuant";
import type { UnriddenStatus } from "../api/generated/UnriddenStatus";
import type { UnriddenTest } from "../api/generated/UnriddenTest";
import type { UnriddenWorker } from "../api/generated/UnriddenWorker";
import { renderWithStore } from "../shell/harness";
import { Unridden } from "./Unridden";
import { failureHint, size } from "./unridden";

const INTEL_MAC = "Sidepull publishes its macOS worker for Apple Silicon (macos-arm64) only, so inspan cannot install local board decisions on an Intel Mac. On an Apple Silicon Mac this means inspan itself runs under Rosetta: install the aarch64-apple-darwin build of inspan, then reopen Settings. Nothing was downloaded, and no hosted model is used in its place.";
const GIB = 2 ** 30;

function quantOf(m: UnriddenModel, over: Partial<UnriddenQuant> = {}): UnriddenQuant {
  const { file, shards, size, required, license, source, sha256, memory, refused, downloads, installed } = m;
  return { id: m.quant, name: "UD-Q4_K_XL", file, shards, size, required, license, source, sha256, memory, refused, runs: true, downloads, installed, ...over };
}

function model(id: string, over: Partial<UnriddenModel> = {}): UnriddenModel {
  const small = id === "e4b";
  const m: UnriddenModel = {
    id,
    name: small ? "Gemma 4 E4B" : "Gemma 4 26B-A4B",
    quant: "ud-q4-k-xl",
    recommended: "ud-q4-k-xl",
    quants: [],
    file: `${id}.gguf`,
    shards: [],
    size: small ? 5_126_306_944 : 17_010_980_576,
    required: small ? 6_000_000_000 : 18_000_000_000,
    license: "Apache-2.0",
    source: `https://models.example/${id}.gguf`,
    sha256: "a".repeat(64),
    hardware: small ? "The smaller, faster option." : "The more accurate option.",
    memory: null,
    refused: null,
    downloads: [
      { id: "worker-cpu", url: "https://releases.example/worker-cpu.tar.gz", size: 4_520_169, license: "Apache-2.0 (Unridden), with llama.cpp (MIT)" },
      { id: `model-${id}`, url: `https://models.example/${id}.gguf`, size: small ? 5_126_306_944 : 17_010_980_576, license: "Apache-2.0" },
    ],
    installed: false,
    active: false,
    ...over,
  };
  return over.quants ? m : { ...m, quants: [quantOf(m)] };
}

function st(over: Partial<UnriddenStatus> = {}): UnriddenStatus {
  return {
    machine: "acme-desktop",
    platform: "linux-x64",
    supported: true,
    refused: null,
    folder: "/srv/inspan/unridden",
    version: "0.4.0",
    flavor: "cpu",
    free: 100_000_000_000,
    memory: null,
    runtime: null,
    active: null,
    models: [model("e4b"), model("26b-a4b")],
    job: null,
    removable: false,
    buildsRuntime: true,
    server: "linked",
    ...over,
  };
}

function installed(active = "e4b", both = false): UnriddenStatus {
  return st({
    runtime: { version: "0.4.0", flavor: "cpu" },
    removable: true,
    buildsRuntime: false,
    active,
    models: [
      model("e4b", { installed: true, active: active === "e4b", downloads: [] }),
      model("26b-a4b", { installed: both, active: active === "26b-a4b", downloads: both ? [] : [model("26b-a4b").downloads[1]!] }),
    ],
  });
}

function job(over: Partial<UnriddenJob> = {}): UnriddenJob {
  return { id: "j1", model: "e4b", quant: "ud-q4-k-xl", stage: "downloading", artifact: "model-e4b", done: 0, total: 5_131_000_000, error: null, note: null, ...over };
}

function wk(state: UnriddenWorker["state"], over: Partial<UnriddenWorker> = {}): UnriddenWorker {
  return { state, reason: null, model: "e4b", weights: "a".repeat(64), device: null, pid: null, limits: null, ...over };
}

const NOT_INSTALLED = wk("unavailable", { reason: "Sidepull is not installed", model: null, weights: null });

function setup(first: UnriddenStatus, worker: UnriddenWorker = NOT_INSTALLED, api: Record<string, unknown> = {}, local = true) {
  const unridden = vi.fn(async () => first);
  const unriddenWorker = vi.fn(async () => worker);
  const typesafeKey = vi.fn();
  const putTypesafeKey = vi.fn();
  const testTypesafeKey = vi.fn();
  const all = { unridden, unriddenWorker, typesafeKey, putTypesafeKey, testTypesafeKey, ...api };
  renderWithStore(<Unridden active local={local} pollMs={5} />, { api: all });
  return all as typeof all & Record<string, ReturnType<typeof vi.fn>>;
}

const state = () => document.getElementById("unridden-state")?.textContent ?? "";
const workerState = () => document.getElementById("unridden-worker-state")?.textContent ?? "";
const card = (name: string) => screen.getByRole("listitem", { name });

describe("Sidepull settings", () => {
  it("names the machine and shows each model card from the server's manifest, with nothing installed", async () => {
    const api = setup(st());
    await waitFor(() => expect(state()).toBe("No model installed."));
    expect(document.getElementById("unridden-machine")?.textContent).toMatch(/acme-desktop \(linux-x64\).*\/srv\/inspan\/unridden, which has 100 GB free.*never falls back to Hosted/);
    expect(document.getElementById("unridden-runtime")?.textContent).toMatch(/first install also fetches Sidepull 0\.4\.0 with its CPU worker/);
    const small = within(card("Gemma 4 E4B"));
    expect(small.getByText("about 5.13 GB")).toBeVisible();
    expect(small.getByText("6.00 GB")).toBeVisible();
    expect(small.getByText("The smaller, faster option.")).toBeVisible();
    expect(small.getAllByText("https://models.example/e4b.gguf")).not.toHaveLength(0);
    expect(small.getByText(/Pinned files to download \(2\)/)).toBeInTheDocument();
    expect(small.getByText(/worker-cpu, 5 MB, Apache-2.0 \(Unridden\), with llama\.cpp \(MIT\)/)).toBeInTheDocument();
    expect(within(card("Gemma 4 26B-A4B")).getByText("about 17.0 GB")).toBeVisible();
    expect(screen.queryByRole("button", { name: "Remove Sidepull" })).toBeNull();
    expect(document.getElementById("unridden-worker")).toBeNull();
    expect(api.typesafeKey).not.toHaveBeenCalled();
  });

  it("renders nothing when Local isn't picked and nothing is installed", async () => {
    const api = setup(st(), NOT_INSTALLED, {}, false);
    await waitFor(() => expect(api.unridden).toHaveBeenCalled());
    await Promise.resolve();
    expect(document.getElementById("unridden-state")).toBeNull();
  });

  it("downloads with progress, then installs and shows the installed model and worker", async () => {
    const user = userEvent.setup();
    let reads = 0;
    const seq = [
      st({ job: job({ done: 1_282_750_000 }) }),
      st({ job: job({ stage: "verifying", done: 5_131_000_000 }) }),
      { ...installed(), job: job({ stage: "done", artifact: null, done: 5_131_000_000 }) },
    ];
    let asked = false;
    const unridden = vi.fn(async () => (asked ? seq[Math.min(reads++, seq.length - 1)]! : st()));
    const installUnridden = vi.fn(async () => {
      asked = true;
      return st({ job: job() });
    });
    let started = false;
    const unriddenWorker = vi.fn(async () => (started ? wk("installed") : NOT_INSTALLED));
    setup(st(), NOT_INSTALLED, { unridden, installUnridden, unriddenWorker });
    await waitFor(() => expect(state()).toBe("No model installed."));
    await user.click(screen.getByRole("button", { name: "Download and install Gemma 4 E4B" }));
    expect(installUnridden).toHaveBeenCalledWith("e4b", "ud-q4-k-xl");
    await waitFor(() => expect(state()).toBe("Installing Gemma 4 E4B."));
    expect(screen.getByRole("button", { name: "Download and install Gemma 4 26B-A4B" })).toBeDisabled();
    await waitFor(() => expect(document.getElementById("unridden-job")?.textContent).toMatch(/Downloading model-e4b for Gemma 4 E4B, 1\.28 GB of 5\.13 GB \(25%\)/));
    expect(screen.getByRole("progressbar", { name: "Install progress for Gemma 4 E4B" })).toHaveAttribute("value", "25");
    started = true;
    await waitFor(() => expect(document.getElementById("unridden-job")?.textContent).toMatch(/Gemma 4 E4B is installed\./));
    expect(screen.queryByRole("progressbar")).toBeNull();
    expect(within(card("Gemma 4 E4B")).getByText("Active")).toBeVisible();
    await waitFor(() => expect(workerState()).toMatch(/^Installed, not running\. Start loads Gemma 4 E4B/));
    expect(document.getElementById("unridden-runtime")?.textContent).toBe("Runtime: Sidepull 0.4.0, CPU worker, is installed.");
  });

  it("keeps polling an install through a failed read, and refreshes the worker once it is done", async () => {
    let reads = 0;
    const unridden = vi.fn(async () => {
      reads += 1;
      if (reads === 1) return st({ job: job() });
      if (reads === 2) throw new ApiError("network", "The board could not reach inspan.", 0, null);
      return { ...installed(), job: job({ stage: "done", artifact: null, done: 5_131_000_000 }) };
    });
    let workers = 0;
    const unriddenWorker = vi.fn(async () => {
      workers += 1;
      if (workers === 1) return NOT_INSTALLED;
      await new Promise((r) => setTimeout(r, 20));
      return wk("installed");
    });
    setup(st(), NOT_INSTALLED, { unridden, unriddenWorker });
    await waitFor(() => expect(document.getElementById("unridden-job")?.textContent).toMatch(/Gemma 4 E4B is installed\./));
    expect(reads).toBeGreaterThanOrEqual(3);
    await waitFor(() => expect(workerState()).toMatch(/^Installed, not running/));
    expect(document.getElementById("unridden-refresh")).toBeNull();
  });

  it("notices a ready worker that exits while the panel is open", async () => {
    let reads = 0;
    const unriddenWorker = vi.fn(async () => (reads++ < 1 ? wk("ready", { pid: 7 }) : wk("unavailable", { reason: "the worker exited" })));
    setup(installed(), wk("ready"), { unriddenWorker });
    await waitFor(() => expect(workerState()).toBe("Unavailable: the worker exited."));
    expect(screen.getByRole("button", { name: "Start" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Test" })).toBeDisabled();
  });

  it("cancels only the install it shows", async () => {
    const user = userEvent.setup();
    const cancelUnridden = vi.fn(async () => {
      throw new ApiError("http", "install j1 is no longer running, so nothing was cancelled", 409, null);
    });
    let reads = 0;
    const unridden = vi.fn(async () => (reads++ === 0 ? st({ job: job() }) : new Promise<never>(() => {})));
    setup(st(), NOT_INSTALLED, { unridden, cancelUnridden });
    await user.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(cancelUnridden).toHaveBeenCalledWith("j1");
    await waitFor(() => expect(document.getElementById("unridden-msg")?.textContent).toBe("install j1 is no longer running, so nothing was cancelled."));
  });

  it("offers to clean up what a failed first install left", async () => {
    setup(st({ removable: true, job: null }), NOT_INSTALLED, {}, false);
    expect(await screen.findByRole("button", { name: "Remove Sidepull" })).toBeEnabled();
  });

  it("repairs a missing runtime while the weights stay installed", async () => {
    const user = userEvent.setup();
    const broken = { ...installed(), runtime: null, buildsRuntime: true, models: installed().models.map((m) => (m.installed ? { ...m, required: 900_000_000, downloads: model("e4b").downloads.slice(0, 1) } : m)) };
    const installUnridden = vi.fn(async () => st({ job: job() }));
    setup(broken, wk("unavailable", { reason: "Sidepull is not installed" }), { installUnridden });
    const small = within(await screen.findByRole("listitem", { name: "Gemma 4 E4B" }));
    expect(small.getByText("900 MB")).toBeVisible();
    await user.click(small.getByRole("button", { name: "Repair the runtime for Gemma 4 E4B" }));
    expect(installUnridden).toHaveBeenCalledWith("e4b", "ud-q4-k-xl");
  });

  it("offers a runtime repair when the machine now needs another worker flavor", async () => {
    setup({ ...installed("e4b", true), flavor: "cuda13", buildsRuntime: true }, wk("installed"));
    const small = within(await screen.findByRole("listitem", { name: "Gemma 4 E4B" }));
    expect(small.getByRole("button", { name: "Repair the runtime for Gemma 4 E4B" })).toBeEnabled();
    expect(screen.queryByText(/Building the runtime also downloads CPython/)).toBeNull();
  });

  it("shows the CPython and Python packages note only when building the runtime on the python path", async () => {
    const first = renderWithStore(<Unridden active local pollMs={5} />, {
      api: {
        unridden: vi.fn(async () => st({ server: "linked", buildsRuntime: true })),
        unriddenWorker: vi.fn(async () => NOT_INSTALLED),
      },
    });
    await waitFor(() => expect(state()).toBe("No model installed."));
    expect(screen.queryByText(/Building the runtime also downloads CPython/)).toBeNull();
    first.view.unmount();

    const second = renderWithStore(<Unridden active local pollMs={5} />, {
      api: {
        unridden: vi.fn(async () => st({ server: "python", buildsRuntime: true })),
        unriddenWorker: vi.fn(async () => NOT_INSTALLED),
      },
    });
    await waitFor(() => expect(state()).toBe("No model installed."));
    expect(screen.getAllByText(/Building the runtime also downloads CPython/).length).toBeGreaterThan(0);
    second.view.unmount();

    renderWithStore(<Unridden active local pollMs={5} />, {
      api: {
        unridden: vi.fn(async () => ({ ...installed(), server: "python" as const, buildsRuntime: false })),
        unriddenWorker: vi.fn(async () => wk("installed")),
      },
    });
    await waitFor(() => expect(workerState()).toMatch(/^Installed, not running/));
    expect(screen.queryByText(/Building the runtime also downloads CPython/)).toBeNull();
  });

  it("notices a model switch made in another session", async () => {
    let switched = false;
    const unridden = vi.fn(async () => (switched ? installed("26b-a4b", true) : installed("e4b", true)));
    setup(installed("e4b", true), wk("installed"), { unridden });
    expect(await screen.findByRole("button", { name: "Make Gemma 4 26B-A4B active" })).toBeVisible();
    switched = true;
    await waitFor(() => expect(screen.getByRole("button", { name: "Make Gemma 4 E4B active" })).toBeVisible());
    expect(screen.queryByRole("button", { name: "Make Gemma 4 26B-A4B active" })).toBeNull();
  });

  it("finds an install that started even though its answer was lost", async () => {
    const user = userEvent.setup();
    let started = false;
    const unridden = vi.fn(async () => (started ? st({ job: job({ done: 1_000_000_000 }) }) : st()));
    const installUnridden = vi.fn(async () => {
      started = true;
      throw new TypeError("Failed to fetch");
    });
    setup(st(), NOT_INSTALLED, { unridden, installUnridden });
    await user.click(await screen.findByRole("button", { name: "Download and install Gemma 4 E4B" }));
    expect(await screen.findByRole("button", { name: "Cancel" })).toBeVisible();
    expect(state()).toBe("Installing Gemma 4 E4B.");
  });

  it("drops a finished install's line once its model is removed", async () => {
    const user = userEvent.setup();
    const removeUnridden = vi.fn(async () => st({ job: job({ stage: "done", artifact: null }) }));
    setup({ ...installed(), job: job({ stage: "done", artifact: null }) }, wk("installed"), { removeUnridden });
    await waitFor(() => expect(document.getElementById("unridden-job")?.textContent).toMatch(/is installed/));
    await user.click(screen.getByRole("button", { name: "Remove Sidepull" }));
    await user.click(screen.getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(state()).toBe("No model installed."));
    expect(document.getElementById("unridden-job")).toBeNull();
  });

  it("cancels a running install and offers a retry", async () => {
    const user = userEvent.setup();
    let cancelled = false;
    const unridden = vi.fn(async () => (cancelled ? st({ job: job({ stage: "cancelled", done: 100 }) }) : st({ job: job({ done: 100 }) })));
    const cancelUnridden = vi.fn(async () => {
      cancelled = true;
      return st({ job: job({ stage: "cancelled", done: 100 }) });
    });
    const installUnridden = vi.fn(async () => st({ job: job() }));
    setup(st(), NOT_INSTALLED, { unridden, cancelUnridden, installUnridden });
    await user.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(cancelUnridden).toHaveBeenCalledWith("j1");
    await waitFor(() => expect(document.getElementById("unridden-job")?.textContent).toMatch(/was cancelled\. Nothing that already worked was changed\./));
    expect(screen.queryByRole("button", { name: "Cancel" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Retry" }));
    expect(installUnridden).toHaveBeenCalledWith("e4b", "ud-q4-k-xl");
  });

  it.each([
    ["checksum", "model-e4b does not match its pinned sha256, so it was discarded and nothing was installed", /pinned checksum and was deleted\. Retry/],
    ["network", "the download of model-e4b stopped at 100 of 5131000000 bytes (connection reset); retry resumes it", /Check this machine's network connection, then Retry/],
  ])("shows a failed install (%s) with what to do next, and retries it", async (_, error, hint) => {
    const user = userEvent.setup();
    const installUnridden = vi.fn(async () => st({ job: job() }));
    setup(st({ job: job({ stage: "failed", error }) }), NOT_INSTALLED, { installUnridden });
    await waitFor(() => expect(document.getElementById("unridden-job")?.textContent).toContain(`Installing Gemma 4 E4B failed: ${error}`));
    expect(screen.getByText(hint)).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Retry" }));
    expect(installUnridden).toHaveBeenCalledWith("e4b", "ud-q4-k-xl");
  });

  it.each(["2", "GPU-2"])("points to the device setting when GPU %s is missing", async (device) => {
    const refused = `decisions.unridden.device is "${device}", and nvidia-smi lists no such GPU (it lists 0 (GPU-0))`;
    const status = installed("e4b", true);
    const models = status.models.map((m) => ({ ...m, recommended: null, required: 0, quants: [quantOf(m, { runs: false })] }));
    setup({ ...status, runtime: { version: status.version, flavor: "cuda12" }, models, supported: false, refused }, wk("installed"));
    expect(await screen.findByText(refused)).toBeVisible();
    expect(state()).toBe("Check the Sidepull device setting.");
    expect(screen.getByText(/Set decisions\.unridden\.device to .*auto.*cpu/)).toBeVisible();
    expect(screen.queryByText(/Repair runtime|Pick Hosted or Off/i)).toBeNull();
    expect(screen.getByRole("button", { name: "Make Gemma 4 26B-A4B active" })).toBeDisabled();
    expect(await screen.findByRole("button", { name: "Start" })).toBeDisabled();
    expect(workerState()).toBe("Installed, not running.");
    expect(screen.queryByText(/Start the worker and wait/)).toBeNull();
  });

  it("points to the server setting when only the other server runs here", async () => {
    const refused = 'Sidepull 0.10.3 publishes no worker bundle for linux-x64, so inspan cannot install local board decisions on this machine. Nothing was downloaded, and no hosted model is used in its place. The Python server runs here on Sidepull 0.6.1. Set decisions.unridden.server to "python" to use it.';
    setup(st({ version: "0.10.3", supported: false, buildsRuntime: false, refused, models: [model("e4b", { installed: true, active: true }), model("26b-a4b")] }));
    expect(await screen.findByText(refused)).toBeVisible();
    expect(state()).toBe("Check the Sidepull server setting.");
    expect(screen.getByText(/Change the server in inspan's config file.*Installed models stay\./)).toBeVisible();
    expect(screen.queryByText(/Pick Hosted or Off/)).toBeNull();
    expect(screen.queryByRole("button", { name: "Repair the runtime for Gemma 4 E4B" })).toBeNull();
    expect(screen.getByRole("button", { name: "Download and install Gemma 4 26B-A4B" })).toBeDisabled();
    expect(document.getElementById("unridden-runtime")?.textContent).toBe("Runtime: Not ready for the linked server.");
    expect(await screen.findByRole("button", { name: "Start" })).toBeDisabled();
    expect(screen.queryByText(/Start the worker and wait/)).toBeNull();
  });

  it.each([
    ["linked", "0.10.3"],
    ["python", "0.6.1"],
  ] as const)("says what a repair fetches for the %s server when its runtime isn't ready", async (server, version) => {
    setup(st({ server, version, flavor: "cuda12", removable: true, active: "e4b", models: [model("e4b", { installed: true, active: true }), model("26b-a4b")] }));
    expect(await screen.findByRole("button", { name: "Repair the runtime for Gemma 4 E4B" })).toBeEnabled();
    const name = server === "python" ? "Python" : "linked";
    expect(document.getElementById("unridden-runtime")?.textContent).toBe(
      `Runtime: Not ready for the ${name} server. Repair runtime fetches Sidepull ${version} with its CUDA 12 worker and keeps the installed models.`,
    );
  });

  it("refuses an unsupported platform before anything downloads, and never offers a hosted fallback", async () => {
    const api = setup(st({ machine: "acme-mac", platform: "macos-x64", supported: false, refused: INTEL_MAC, flavor: null, models: [model("e4b", { required: 0, downloads: [] }), model("26b-a4b", { required: 0, downloads: [] })] }));
    await waitFor(() => expect(state()).toBe("This machine can't run a local model."));
    expect(document.getElementById("unridden-refused")?.textContent).toContain(INTEL_MAC);
    expect(screen.getByText(/install the Apple Silicon build of inspan/)).toBeVisible();
    for (const name of ["Gemma 4 E4B", "Gemma 4 26B-A4B"]) {
      expect(screen.getByRole("button", { name: `Download and install ${name}` })).toBeDisabled();
    }
    expect(screen.queryByText(/Pinned files to download/)).toBeNull();
    expect(api.typesafeKey).not.toHaveBeenCalled();
    expect(api.testTypesafeKey).not.toHaveBeenCalled();
  });

  it("shows an Apple Silicon Mac the Metal worker and steers a Mac short on memory to the model that fits", async () => {
    const refused = "Gemma 4 26B-A4B needs about 18 GiB of memory left free while it runs on the GPU, and inspan keeps 8 GiB more for the system and your apps, so it needs a machine with at least 26 GiB of memory. This machine has 24 GiB. Install Gemma 4 E4B instead. Nothing was downloaded.";
    const installUnridden = vi.fn(async () => st());
    setup(
      st({
        machine: "acme-mac",
        platform: "macos-arm64",
        version: "0.5.0",
        flavor: "metal",
        memory: 24 * GIB,
        models: [
          model("e4b", { hardware: "Runs on the Apple GPU through Metal.", memory: 6 * GIB }),
          model("26b-a4b", { hardware: "Runs on the Apple GPU through Metal.", memory: 18 * GIB, refused }),
        ],
      }),
      NOT_INSTALLED,
      { installUnridden },
    );
    await waitFor(() => expect(document.getElementById("unridden-runtime")?.textContent).toContain("Sidepull 0.5.0 with its Metal (Apple GPU) worker"));
    expect(document.getElementById("unridden-refused")).toBeNull();
    const small = within(card("Gemma 4 E4B"));
    const large = within(card("Gemma 4 26B-A4B"));
    expect(small.getByText("Leave about 6 GiB free while it runs at the default context. This machine has 24 GiB.")).toBeVisible();
    expect(small.getByText("Runs on the Apple GPU through Metal.")).toBeVisible();
    expect(small.queryByText(refused)).toBeNull();
    expect(large.getByText("Leave about 18 GiB free while it runs at the default context. This machine has 24 GiB.")).toHaveClass("bad");
    expect(large.getByText(refused)).toBeVisible();
    expect(screen.getByRole("button", { name: "Download and install Gemma 4 26B-A4B" })).toBeDisabled();
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: "Download and install Gemma 4 E4B" }));
    expect(installUnridden).toHaveBeenCalledWith("e4b", "ud-q4-k-xl");
  });

  it("leaves the memory line off where Sidepull has not measured it", async () => {
    setup(st());
    await waitFor(() => expect(document.getElementById("unridden-runtime")?.textContent).toContain("CPU worker"));
    expect(screen.queryByText(/GiB free while it runs/)).toBeNull();
  });

  it("says how to fix missing OpenMP", async () => {
    setup(st({ supported: false, refused: "the Sidepull worker needs OpenMP's libgomp.so.1 (the libgomp1 package on Debian and Ubuntu, libgomp on Fedora), which this machine does not have. Nothing was downloaded." }));
    await waitFor(() => expect(document.getElementById("unridden-refused")?.textContent).toMatch(/libgomp1 package/));
    expect(screen.getByText("Install OpenMP with the system's package manager, then reopen Settings.")).toBeVisible();
  });

  it("shows the server's refusal of an install, such as a full disk", async () => {
    const user = userEvent.setup();
    const installUnridden = vi.fn(async () => {
      throw new ApiError("http", "installing Gemma 4 E4B needs about 6.0 GB of free disk space in /srv/inspan/unridden, and it has 2.0 GB. Nothing was downloaded.", 507, null);
    });
    setup(st(), NOT_INSTALLED, { installUnridden });
    await user.click(await screen.findByRole("button", { name: "Download and install Gemma 4 E4B" }));
    await waitFor(() => expect(document.getElementById("unridden-msg")?.textContent).toMatch(/Nothing was downloaded\. Free up disk space in \/srv\/inspan\/unridden, then try again\./));
  });

  it("won't start an install the disk can't hold", async () => {
    setup(st({ free: 1_000_000_000 }));
    const small = within(await screen.findByRole("listitem", { name: "Gemma 4 E4B" }));
    expect(small.getByText("6.00 GB, and 1.00 GB is free.")).toBeVisible();
    expect(small.getByRole("button", { name: "Download and install Gemma 4 E4B" })).toBeDisabled();
    expect(small.getByText(/Not enough free disk space/)).toBeVisible();
  });

  it("starts the worker, polls it from starting to ready, and tests it with no hosted request", async () => {
    const user = userEvent.setup();
    let started = 0;
    const ready = wk("ready", { pid: 41, device: "GPU 0 (Acme X)" });
    const unriddenWorker = vi.fn(async () => (started === 0 ? wk("installed") : started++ < 3 ? wk("starting", { pid: 41 }) : ready));
    const unriddenWorkerAct = vi.fn(async () => {
      started = 1;
      return wk("starting", { pid: 41 });
    });
    const testUnridden = vi.fn(async (): Promise<UnriddenTest> => ({ ok: true, code: null, message: null, latencyMs: 87, answers: { q1: { kind: "choice" } }, worker: ready }));
    const api = setup(installed(), wk("installed"), { unriddenWorker, unriddenWorkerAct, testUnridden });
    await waitFor(() => expect(workerState()).toMatch(/^Installed, not running/));
    expect(screen.getByRole("button", { name: "Test" })).toBeDisabled();
    expect(screen.getByText(/Start the worker and wait for it to be ready first/)).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Start" }));
    expect(unriddenWorkerAct).toHaveBeenCalledWith("start");
    await waitFor(() => expect(workerState()).toBe("Starting: loading Gemma 4 E4B. This can take minutes."));
    await waitFor(() => expect(workerState()).toBe("Ready, running Gemma 4 E4B on GPU 0 (Acme X)."));
    expect(state()).toBe("Ready, running Gemma 4 E4B on GPU 0 (Acme X).");
    await user.click(screen.getByRole("button", { name: "Test" }));
    await waitFor(() => expect(document.getElementById("unridden-tested")?.textContent).toBe("The local model answered the made-up test question in 87 ms. Nothing left this machine."));
    expect(testUnridden).toHaveBeenCalledTimes(1);
    expect(api.typesafeKey).not.toHaveBeenCalled();
    expect(api.testTypesafeKey).not.toHaveBeenCalled();
  });

  it("shows an unavailable worker's reason and a failed test", async () => {
    const user = userEvent.setup();
    let now = wk("ready", { pid: 7 });
    const unriddenWorker = vi.fn(async () => now);
    const testUnridden = vi.fn(async (): Promise<UnriddenTest> => {
      now = wk("unavailable", { reason: "the worker exited" });
      return { ok: false, code: "unavailable", message: "the worker's model backend stopped", latencyMs: null, answers: null, worker: now };
    });
    setup(installed(), now, { unriddenWorker, testUnridden });
    await user.click(await screen.findByRole("button", { name: "Test" }));
    await waitFor(() => expect(document.getElementById("unridden-tested")?.textContent).toBe("the worker's model backend stopped (unavailable)"));
    expect(workerState()).toBe("Unavailable: the worker exited.");
    expect(screen.getByRole("button", { name: "Start" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Test" })).toBeDisabled();
  });

  it("hides a test result once a different worker is ready", async () => {
    const user = userEvent.setup();
    let reads = 0;
    const unriddenWorker = vi.fn(async () => (reads++ < 2 ? wk("ready", { pid: 7 }) : wk("ready", { pid: 8, model: "26b-a4b", weights: "b".repeat(64) })));
    const testUnridden = vi.fn(async (): Promise<UnriddenTest> => ({ ok: true, code: null, message: null, latencyMs: 9, answers: {}, worker: wk("ready", { pid: 7 }) }));
    setup(installed("e4b", true), wk("ready", { pid: 7 }), { unriddenWorker, testUnridden });
    await user.click(await screen.findByRole("button", { name: "Test" }));
    await waitFor(() => expect(document.getElementById("unridden-tested")).not.toBeNull());
    await waitFor(() => expect(workerState()).toBe("Ready, running Gemma 4 26B-A4B."));
    expect(document.getElementById("unridden-tested")).toBeNull();
  });

  it("keeps a stop's answer over an older worker read that lands after it", async () => {
    const user = userEvent.setup();
    const late: ((w: UnriddenWorker) => void)[] = [];
    let reads = 0;
    const unriddenWorker = vi.fn(async () => (reads++ === 0 ? wk("ready", { pid: 7 }) : new Promise<UnriddenWorker>((r) => late.push(r))));
    const unriddenWorkerAct = vi.fn(async () => wk("stopped"));
    setup(installed(), wk("ready", { pid: 7 }), { unriddenWorker, unriddenWorkerAct });
    await waitFor(() => expect(reads).toBeGreaterThanOrEqual(2));
    await user.click(screen.getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(workerState()).toMatch(/^Stopped\./));
    late[0]?.(wk("ready", { pid: 7 }));
    await new Promise((r) => setTimeout(r, 10));
    expect(workerState()).toMatch(/^Stopped\./);
    expect(screen.getByRole("button", { name: "Test" })).toBeDisabled();
  });

  it("keeps a newer worker read over a start's answer that lands after it", async () => {
    const user = userEvent.setup();
    let answer: (w: UnriddenWorker) => void = () => {};
    let started = false;
    const unriddenWorker = vi.fn(async () => (started ? wk("ready", { pid: 41 }) : wk("installed")));
    const unriddenWorkerAct = vi.fn(
      () =>
        new Promise<UnriddenWorker>((r) => {
          started = true;
          answer = r;
        }),
    );
    setup(installed(), wk("installed"), { unriddenWorker, unriddenWorkerAct });
    await waitFor(() => expect(workerState()).toMatch(/^Installed, not running/));
    await user.click(screen.getByRole("button", { name: "Start" }));
    await waitFor(() => expect(workerState()).toMatch(/^Ready, running/));
    await act(async () => answer(wk("starting", { pid: 41 })));
    expect(workerState()).toMatch(/^Ready, running/);
  });

  it("keeps a newer worker read over a test's answer that lands after it", async () => {
    const user = userEvent.setup();
    let answer: (t: UnriddenTest) => void = () => {};
    let switched = false;
    const other = wk("ready", { pid: 8, model: "26b-a4b", weights: "b".repeat(64) });
    const unriddenWorker = vi.fn(async () => (switched ? other : wk("ready", { pid: 7 })));
    const testUnridden = vi.fn(
      () =>
        new Promise<UnriddenTest>((r) => {
          switched = true;
          answer = r;
        }),
    );
    setup(installed("e4b", true), wk("ready", { pid: 7 }), { unriddenWorker, testUnridden });
    await user.click(await screen.findByRole("button", { name: "Test" }));
    await waitFor(() => expect(workerState()).toBe("Ready, running Gemma 4 26B-A4B."));
    answer({ ok: true, code: null, message: null, latencyMs: 9, answers: {}, worker: wk("ready", { pid: 7 }) });
    await new Promise((r) => setTimeout(r, 10));
    expect(workerState()).toBe("Ready, running Gemma 4 26B-A4B.");
    expect(document.getElementById("unridden-tested")).toBeNull();
  });

  it("drops an older worker read once a newer one is sent", async () => {
    const user = userEvent.setup();
    const reads: ((w: UnriddenWorker) => void)[] = [];
    let answer: (w: UnriddenWorker) => void = () => {};
    let first = true;
    const unriddenWorker = vi.fn((): Promise<UnriddenWorker> => {
      if (first) {
        first = false;
        return Promise.resolve(wk("installed"));
      }
      return new Promise((r) => reads.push(r));
    });
    const unriddenWorkerAct = vi.fn(() => new Promise<UnriddenWorker>((r) => (answer = r)));
    setup(installed(), wk("installed"), { unriddenWorker, unriddenWorkerAct });
    await waitFor(() => expect(workerState()).toMatch(/^Installed, not running/));
    await user.click(screen.getByRole("button", { name: "Start" }));
    const before = reads.length;
    await act(async () => answer(wk("starting", { pid: 41 })));
    await waitFor(() => expect(reads.length).toBeGreaterThanOrEqual(before + 2));
    await act(async () => reads[before]?.(wk("ready", { pid: 41 })));
    expect(workerState()).toBe("Starting: loading Gemma 4 E4B. This can take minutes.");
    await act(async () => reads[reads.length - 1]?.(wk("ready", { pid: 41 })));
    expect(workerState()).toMatch(/^Ready, running/);
  });

  it("shows a failed test and rereads the worker when a newer read landed first", async () => {
    const user = userEvent.setup();
    let answer: (t: UnriddenTest) => void = () => {};
    let gone = false;
    let testing = false;
    let during = 0;
    const exited = wk("unavailable", { reason: "the worker exited", model: "e4b" });
    const unriddenWorker = vi.fn(async () => {
      if (testing) during++;
      return gone ? exited : wk("ready", { pid: 7 });
    });
    const testUnridden = vi.fn(
      () =>
        new Promise<UnriddenTest>((r) => {
          testing = true;
          answer = r;
        }),
    );
    setup(installed(), wk("ready", { pid: 7 }), { unriddenWorker, testUnridden });
    await user.click(await screen.findByRole("button", { name: "Test" }));
    await waitFor(() => expect(during).toBeGreaterThanOrEqual(1));
    gone = true;
    await act(async () => answer({ ok: false, code: "unavailable", message: "the worker's model backend stopped", latencyMs: null, answers: null, worker: exited }));
    expect(document.getElementById("unridden-tested")?.textContent).toBe("the worker's model backend stopped (unavailable)");
    await waitFor(() => expect(workerState()).toBe("Unavailable: the worker exited."));
  });

  it("stops and unloads the worker", async () => {
    const user = userEvent.setup();
    let now = wk("ready", { pid: 7 });
    const unriddenWorker = vi.fn(async () => now);
    const unriddenWorkerAct = vi.fn(async (what: string) => (now = what === "stop" ? wk("stopped") : wk("installed")));
    setup(installed(), now, { unriddenWorker, unriddenWorkerAct });
    await user.click(await screen.findByRole("button", { name: "Unload" }));
    expect(unriddenWorkerAct).toHaveBeenCalledWith("unload");
    await waitFor(() => expect(workerState()).toMatch(/^Installed, not running/));
    await user.click(screen.getByRole("button", { name: "Stop" }));
    expect(unriddenWorkerAct).toHaveBeenCalledWith("stop");
    await waitFor(() => expect(workerState()).toMatch(/^Stopped\. It stays stopped until you start it/));
    expect(screen.getByRole("button", { name: "Stop" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Start" })).toBeEnabled();
  });

  it("switches the active model only after confirmation", async () => {
    const user = userEvent.setup();
    const activateUnridden = vi.fn(async () => installed("26b-a4b", true));
    setup(installed("e4b", true), wk("ready"), { activateUnridden });
    await user.click(await screen.findByRole("button", { name: "Make Gemma 4 26B-A4B active" }));
    expect(screen.getByText(/Make Gemma 4 26B-A4B the active model\? A running worker restarts on it/)).toBeVisible();
    expect(screen.getByRole("button", { name: "Keep it" })).toHaveFocus();
    await user.click(screen.getByRole("button", { name: "Keep it" }));
    expect(activateUnridden).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Make Gemma 4 26B-A4B active" }));
    await user.click(screen.getByRole("button", { name: "Switch" }));
    expect(activateUnridden).toHaveBeenCalledWith("26b-a4b");
    await waitFor(() => expect(within(card("Gemma 4 26B-A4B")).getByText("Active")).toBeVisible());
    expect(document.getElementById("unridden-msg")?.textContent).toBe("Gemma 4 26B-A4B is the active model.");
  });

  it("removes a model, then all of Sidepull, only after confirmation and only inspan's files", async () => {
    const user = userEvent.setup();
    const removeUnriddenModel = vi.fn(async () => installed("e4b", false));
    const removeUnridden = vi.fn(async () => st());
    setup(installed("e4b", true), wk("installed"), { removeUnriddenModel, removeUnridden });
    await user.click(await screen.findByRole("button", { name: "Remove Gemma 4 26B-A4B" }));
    expect(screen.getByText(/deletes the 17\.0 GB model file it recorded, as long as the file is unchanged since inspan wrote it or still matches its sha256\./)).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Keep it" }));
    expect(removeUnriddenModel).not.toHaveBeenCalled();
    await user.click(screen.getByRole("button", { name: "Remove Gemma 4 26B-A4B" }));
    await user.click(screen.getByRole("button", { name: "Remove" }));
    expect(removeUnriddenModel).toHaveBeenCalledWith("26b-a4b");
    await waitFor(() => expect(screen.queryByRole("button", { name: "Remove Gemma 4 26B-A4B" })).toBeNull());
    await user.click(screen.getByRole("button", { name: "Remove Sidepull" }));
    expect(screen.getByText(/deletes what it manages in \/srv\/inspan\/unridden: the runtime folders and everything in them, downloads finished or not, staging folders, its record, and each model file that is unchanged since inspan wrote it or matches its pinned sha256\. In each run folder it made for the worker, there or in the system's temporary folder, it deletes the socket and the log, then the folder once empty\. Other files stay\./)).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Remove" }));
    expect(removeUnridden).toHaveBeenCalledTimes(1);
    await waitFor(() => expect(state()).toBe("No model installed."));
    expect(document.getElementById("unridden-msg")?.textContent).toBe("Sidepull was removed. Other files in its folder were left alone.");
  });

  it("counts every file of a sharded model in its card and its removal", async () => {
    const user = userEvent.setup();
    const pair = model("pair", {
      name: "Pair",
      file: "pair.gguf",
      shards: ["pair-engram.gguf_file"],
      size: 41_000_000_000,
      required: 41_500_000_000,
      memory: 21_000_000_000,
      downloads: [
        { id: "model-pair", url: "https://models.example/pair.gguf", size: 20_000_000_000, license: "Apache-2.0" },
        { id: "model-pair-engram", url: "https://models.example/pair-engram.gguf_file", size: 21_000_000_000, license: "Apache-2.0" },
      ],
    });
    const status = st({ free: 40_000_000_000, models: [model("e4b"), pair] });
    const removeUnriddenModel = vi.fn(async () => installed("e4b"));
    setup(status, NOT_INSTALLED, { removeUnriddenModel });
    const c = within(await screen.findByRole("listitem", { name: "Pair" }));
    expect(c.getByText("about 41.0 GB in 2 files")).toBeVisible();
    expect(c.getByText("pair.gguf, pair-engram.gguf_file")).toBeVisible();
    expect(c.getByText("41.5 GB, and 40.0 GB is free.")).toHaveClass("bad");
    expect(c.getByText(/Pinned files to download \(2\)/)).toBeInTheDocument();
    expect(c.getByText(/model-pair-engram, 21\.0 GB, Apache-2\.0/)).toBeInTheDocument();
    expect(within(card("Gemma 4 E4B")).queryByText("Files")).toBeNull();
    expect(c.getByText(/Leave about 20 GiB of host memory free for the shard files the worker keeps there/)).toBeVisible();

    const kept = installed("pair");
    kept.models = [model("e4b", { installed: true, downloads: [] }), { ...pair, installed: true, active: true, required: 0, downloads: [] }];
    setup(kept, wk("installed", { model: "pair" }), { removeUnriddenModel });
    await user.click((await screen.findAllByRole("button", { name: "Remove Pair" })).at(-1)!);
    expect(screen.getByText("Remove Pair? Inspan stops the worker if it runs this model and deletes the 2 model files it recorded, 41.0 GB in all, each as long as it is unchanged since inspan wrote it or still matches its sha256. A file another installed model still uses stays.")).toBeVisible();
  });

  const GLIMMER = "glimmer-1.5-30b";
  const NVFP4_REFUSED = "Muse Glimmer 1.5 30B NVFP4 needs an NVIDIA GPU with compute capability 10.0 or newer under the CUDA worker, and the worker here runs on the CPU. UD-Q4_K_XL runs here.";

  function glimmer(shown: string, over: { nvfp4?: Partial<UnriddenQuant>; ud?: Partial<UnriddenQuant>; model?: Partial<UnriddenModel> } = {}): UnriddenModel {
    const quant = (id: string, name: string, size: number, more: Partial<UnriddenQuant> = {}): UnriddenQuant => ({
      id,
      name,
      file: `Muse-Glimmer-1.5-30B-${name}.gguf`,
      shards: [],
      size,
      required: size + 500_000_000,
      license: "Apache-2.0",
      source: `https://models.example/Muse-Glimmer-1.5-30B-${name}.gguf`,
      sha256: "b".repeat(64),
      memory: null,
      refused: null,
      runs: true,
      downloads: [{ id: `model-${GLIMMER}-${id}`, url: `https://models.example/Muse-Glimmer-1.5-30B-${name}.gguf`, size, license: "Apache-2.0" }],
      installed: false,
      ...more,
    });
    const quants = [quant("nvfp4", "NVFP4", 16_358_746_144, over.nvfp4), quant("ud-q4-k-xl", "UD-Q4_K_XL", 15_686_273_120, over.ud)];
    const q = quants.find((x) => x.id === shown)!;
    const { file, shards, size, required, license, source, sha256, memory, refused, downloads } = q;
    return { id: GLIMMER, name: "Muse Glimmer 1.5 30B", quant: q.id, recommended: shown, quants, file, shards, size, required, license, source, sha256, hardware: "The most accurate option.", memory, refused, downloads, installed: false, active: false, ...over.model };
  }

  const picker = (c: ReturnType<typeof within>) => c.getByRole("combobox", { name: "Quantization" }) as HTMLSelectElement;
  const options = (select: HTMLSelectElement) => [...select.options].map((o) => o.textContent);

  it("offers each quant of a model, recommends the one this machine runs, and installs the one picked", async () => {
    const user = userEvent.setup();
    const installUnridden = vi.fn(async () => st({ job: job({ model: GLIMMER, quant: "ud-q4-k-xl" }) }));
    setup(st({ models: [model("e4b"), glimmer("ud-q4-k-xl", { nvfp4: { refused: NVFP4_REFUSED, runs: false } })] }), NOT_INSTALLED, { installUnridden });
    const c = within(await screen.findByRole("listitem", { name: "Muse Glimmer 1.5 30B" }));
    expect(within(card("Gemma 4 E4B")).queryByRole("combobox", { name: "Quantization" })).toBeNull();
    expect(picker(c).value).toBe("ud-q4-k-xl");
    expect(options(picker(c))).toEqual(["NVFP4 (not for this machine)", "UD-Q4_K_XL (recommended here)"]);
    expect(c.getByText("about 15.7 GB")).toBeVisible();

    await user.selectOptions(picker(c), "nvfp4");
    expect(c.getByText("about 16.4 GB")).toBeVisible();
    expect(c.getByText(NVFP4_REFUSED)).toBeVisible();
    expect(c.getByRole("button", { name: "Download and install Muse Glimmer 1.5 30B NVFP4" })).toBeDisabled();

    await user.selectOptions(picker(c), "ud-q4-k-xl");
    expect(c.queryByText(NVFP4_REFUSED)).toBeNull();
    await user.click(c.getByRole("button", { name: "Download and install Muse Glimmer 1.5 30B UD-Q4_K_XL" }));
    expect(installUnridden).toHaveBeenCalledWith(GLIMMER, "ud-q4-k-xl");
  });

  it("on a Blackwell GPU picks NVFP4 and still installs UD-Q4_K_XL when asked", async () => {
    const user = userEvent.setup();
    const installUnridden = vi.fn(async () => st({ job: job({ model: GLIMMER, quant: "ud-q4-k-xl" }) }));
    setup(st({ flavor: "cuda13", models: [glimmer("nvfp4")] }), NOT_INSTALLED, { installUnridden });
    const c = within(await screen.findByRole("listitem", { name: "Muse Glimmer 1.5 30B" }));
    expect(picker(c).value).toBe("nvfp4");
    expect(options(picker(c))).toEqual(["NVFP4 (recommended here)", "UD-Q4_K_XL"]);
    expect(c.getByText("about 16.4 GB")).toBeVisible();
    await user.selectOptions(picker(c), "ud-q4-k-xl");
    expect(c.getByText("about 15.7 GB")).toBeVisible();
    await user.click(c.getByRole("button", { name: "Download and install Muse Glimmer 1.5 30B UD-Q4_K_XL" }));
    expect(installUnridden).toHaveBeenCalledWith(GLIMMER, "ud-q4-k-xl");
  });

  it("swaps an installed quant for the one picked and keeps the model's own actions", async () => {
    const user = userEvent.setup();
    const installUnridden = vi.fn(async () => st({ job: job({ model: GLIMMER, quant: "ud-q4-k-xl" }) }));
    const on = glimmer("nvfp4", { nvfp4: { installed: true, required: 0, downloads: [] }, model: { installed: true, active: true, required: 0, downloads: [] } });
    const status = { ...installed(GLIMMER), models: [model("e4b", { installed: true, downloads: [] }), on] };
    setup(status, wk("installed", { model: GLIMMER }), { installUnridden });
    const c = within(await screen.findByRole("listitem", { name: "Muse Glimmer 1.5 30B" }));
    expect(options(picker(c))).toEqual(["NVFP4 (recommended here, installed)", "UD-Q4_K_XL"]);
    expect(c.getByText("None: it is installed.")).toBeVisible();
    expect(c.queryByRole("button", { name: /^Download and install/ })).toBeNull();
    await user.selectOptions(picker(c), "ud-q4-k-xl");
    expect(c.getByText("Installing UD-Q4_K_XL replaces the installed NVFP4 once it is in place.")).toBeVisible();
    expect(c.getByRole("button", { name: "Remove Muse Glimmer 1.5 30B" })).toBeEnabled();
    await user.click(c.getByRole("button", { name: "Download and install Muse Glimmer 1.5 30B UD-Q4_K_XL" }));
    expect(installUnridden).toHaveBeenCalledWith(GLIMMER, "ud-q4-k-xl");
  });

  it("says why an installed quant no longer runs here and offers nothing that would fail", async () => {
    const user = userEvent.setup();
    const stuck = glimmer("nvfp4", { nvfp4: { installed: true, required: 0, downloads: [], refused: NVFP4_REFUSED, runs: false }, model: { installed: true, required: 0, downloads: [] } });
    const status = { ...installed("e4b"), buildsRuntime: true, models: [model("e4b", { installed: true, active: true, downloads: [] }), stuck] };
    setup(status, wk("installed", { model: "e4b" }));
    const c = within(await screen.findByRole("listitem", { name: "Muse Glimmer 1.5 30B" }));
    expect(c.getByText(NVFP4_REFUSED)).toBeVisible();
    expect(c.getByRole("button", { name: "Make Muse Glimmer 1.5 30B active" })).toBeDisabled();
    expect(c.getByRole("button", { name: "Repair the runtime for Muse Glimmer 1.5 30B" })).toBeDisabled();
    await user.selectOptions(picker(c), "ud-q4-k-xl");
    expect(c.getByRole("button", { name: "Download and install Muse Glimmer 1.5 30B UD-Q4_K_XL" })).toBeEnabled();
  });

  it("offers a runtime repair when the installed worker can't run a quant this machine runs", async () => {
    const user = userEvent.setup();
    const installUnridden = vi.fn(async () => st({ job: job({ model: GLIMMER, quant: "nvfp4" }) }));
    const stale = glimmer("nvfp4", { nvfp4: { installed: true, required: 0, downloads: [], runs: false }, model: { installed: true, required: 0, downloads: [] } });
    const status = { ...installed("e4b"), flavor: "cuda13" as const, buildsRuntime: true, models: [model("e4b", { installed: true, active: true, downloads: [] }), stale] };
    setup(status, wk("installed", { model: "e4b" }), { installUnridden });
    const c = within(await screen.findByRole("listitem", { name: "Muse Glimmer 1.5 30B" }));
    expect(await screen.findByRole("button", { name: "Start" })).toBeEnabled();
    expect(c.getByText("The installed worker can't run Muse Glimmer 1.5 30B NVFP4. Repair runtime rebuilds it for this machine.")).toBeVisible();
    expect(c.getByRole("button", { name: "Make Muse Glimmer 1.5 30B active" })).toBeDisabled();
    await user.click(c.getByRole("button", { name: "Repair the runtime for Muse Glimmer 1.5 30B" }));
    expect(installUnridden).toHaveBeenCalledWith(GLIMMER, "nvfp4");
  });

  it("offers repair instead of Start when a driver downgrade blocks the active worker", async () => {
    const status = installed();
    const models = status.models.map((m) => m.active ? { ...m, quants: [quantOf(m, { runs: false })] } : m);
    setup({ ...status, runtime: { version: status.version, flavor: "cuda13" }, flavor: "cuda12", buildsRuntime: true, models }, wk("installed"));
    expect(await screen.findByRole("button", { name: "Start" })).toBeDisabled();
    expect(screen.queryByText(/Start the worker and wait/)).toBeNull();
    expect(screen.getByText(/Repair runtime rebuilds it for this machine/)).toBeVisible();
    expect(screen.getByRole("button", { name: "Repair the runtime for Gemma 4 E4B" })).toBeEnabled();
  });

  it("turns off a runtime repair the install would refuse and says why", async () => {
    const stuck = glimmer("nvfp4", { nvfp4: { installed: true, required: 0, downloads: [], refused: NVFP4_REFUSED }, model: { installed: true, active: true, required: 0, downloads: [] } });
    setup({ ...installed(GLIMMER), buildsRuntime: true, models: [stuck] }, wk("installed", { model: GLIMMER }));
    const c = within(await screen.findByRole("listitem", { name: "Muse Glimmer 1.5 30B" }));
    expect(c.getByRole("button", { name: "Repair the runtime for Muse Glimmer 1.5 30B" })).toBeDisabled();
    expect(c.getByText(NVFP4_REFUSED)).toBeVisible();
  });

  it("gives a refused quant's own disk need, not the installed quant's", async () => {
    const user = userEvent.setup();
    const on = glimmer("ud-q4-k-xl", { ud: { installed: true, required: 0, downloads: [] }, nvfp4: { refused: NVFP4_REFUSED, runs: false, required: 0, downloads: [] }, model: { installed: true, active: true, required: 0, downloads: [] } });
    setup({ ...installed(GLIMMER), models: [on] }, wk("installed", { model: GLIMMER }));
    const c = within(await screen.findByRole("listitem", { name: "Muse Glimmer 1.5 30B" }));
    expect(c.getByText("None: it is installed.")).toBeVisible();
    await user.selectOptions(picker(c), "nvfp4");
    expect(c.queryByText("None: it is installed.")).toBeNull();
    expect(c.getByText(NVFP4_REFUSED)).toBeVisible();
  });

  it("names the quant of a failed install and retries that quant", async () => {
    const user = userEvent.setup();
    const installUnridden = vi.fn(async () => st({ job: job({ model: GLIMMER, quant: "nvfp4" }) }));
    const failed = job({ model: GLIMMER, quant: "nvfp4", stage: "failed", artifact: null, error: "the download stopped" });
    setup(st({ flavor: "cuda13", models: [glimmer("nvfp4")], job: failed }), NOT_INSTALLED, { installUnridden });
    expect(await screen.findByText("Installing Muse Glimmer 1.5 30B NVFP4 failed: the download stopped.")).toBeVisible();
    await user.click(screen.getByRole("button", { name: "Retry" }));
    expect(installUnridden).toHaveBeenCalledWith(GLIMMER, "nvfp4");
  });

  it("shows a load failure", async () => {
    setup(st(), NOT_INSTALLED, { unridden: vi.fn(async () => { throw new ApiError("http", "this inspan keeps no state directory, so it cannot install Sidepull", 503, null); }) });
    await waitFor(() => expect(state()).toBe("Could not read the Sidepull install: this inspan keeps no state directory, so it cannot install Sidepull"));
  });
});

describe("unridden helpers", () => {
  it("shows zero bytes as zero", () => {
    expect(size(0)).toBe("0 B");
  });

  it("formats sizes in decimal units", () => {
    expect(size(5_126_306_944)).toBe("5.13 GB");
    expect(size(17_010_980_576)).toBe("17.0 GB");
    expect(size(786_443_273)).toBe("786 MB");
    expect(size(2_000)).toBe("2 KB");
  });

  it("gives a generic next step for an unknown failure", () => {
    expect(failureHint("uv sync exited with 1")).toBe("Retry the install, or remove Sidepull and install again.");
    expect(failureHint(null)).toBe("Retry the install, or remove Sidepull and install again.");
  });
});
