import { Suspense } from "react";
import { lazyPart, PartGuard } from "../shell/lazy";

export const LazyGraph = lazyPart(() => import("./Graph").then((m) => m.GraphPane));

export function GraphBody() {
  return (
    <PartGuard name="The graph">
      <Suspense fallback={<p className="pane-note">Loading the graph.</p>}>
        <LazyGraph />
      </Suspense>
    </PartGuard>
  );
}
