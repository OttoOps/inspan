import { LazyGraph } from "./graph/lazy";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { createBoardApi } from "./api/board";
import { isLoopbackHost, readCsrfToken } from "./api/csrf";
import { createHttpClient } from "./api/http";
import { createLayoutClient } from "./api/layouts";
import { createOpenVsxClient, createThemeClient, createThemeSessionClient } from "./api/themes";
import { watchPeeks } from "./layout/intent";
import { App, InspectorDrawer, Workbench } from "./shell/App";
import { initialView } from "./shell/views";
import { browserEventSource } from "./store/eventSource";
import { BoardStoreProvider } from "./store/react";
import { createBoardStore } from "./store/store";
import { loadPrefs, safeStorage, serverSkin } from "./theme/prefs";
import "./theme/tokens.css";
import "./theme/aliases.css";
import "./theme/base.css";
import "./shell/shell.css";
import "./layout/ink.css";

const storage = safeStorage();
const loopback = isLoopbackHost(window.location.hostname);
const http = createHttpClient({ csrf: readCsrfToken(), loopback });
const store = createBoardStore({
  api: createBoardApi(http),
  layouts: createLayoutClient(http),
  eventSource: browserEventSource,
  loopback,
  visible: () => document.visibilityState === "visible",
});

document.addEventListener("visibilitychange", () => {
  if (document.visibilityState === "visible") store.reconnect();
});
window.addEventListener("online", () => store.reconnect());
window.addEventListener("offline", () => store.networkLost());
window.addEventListener("pageshow", (e) => {
  if (e.persisted) store.reconnect();
});
store.start();

const root = document.getElementById("root");
if (!root) throw new Error("index.html has no #root element");
const firstView = initialView(storage);
if (firstView === "dispatch") Workbench.preload().catch(() => undefined);
if (firstView === "queue") LazyGraph.warm();
window.addEventListener(
  "load",
  () => {
    InspectorDrawer.warm();
    LazyGraph.warm();
  },
  { once: true },
);
watchPeeks();
createRoot(root).render(
  <StrictMode>
    <BoardStoreProvider store={store}>
      <App initialPrefs={loadPrefs(storage, serverSkin())} storage={storage} themes={createThemeClient(http)} openVsx={createOpenVsxClient(http)} themeSessions={createThemeSessionClient(http)} />
    </BoardStoreProvider>
  </StrictMode>,
);
