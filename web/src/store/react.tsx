import { createContext, useContext, useMemo, useSyncExternalStore, type ReactNode } from "react";
import { flowRead, type BoardStore, type BoardStoreState, type FlowRead } from "./store";

const StoreContext = createContext<BoardStore | null>(null);

export function BoardStoreProvider({ store, children }: { store: BoardStore; children: ReactNode }) {
  return <StoreContext.Provider value={store}>{children}</StoreContext.Provider>;
}

export function useOptionalBoardStore(): BoardStore | null {
  return useContext(StoreContext);
}

export function useBoardStore(): BoardStore {
  const store = useContext(StoreContext);
  if (!store) throw new Error("useBoardStore needs a BoardStoreProvider above it");
  return store;
}

export function useBoard<T>(select: (state: BoardStoreState) => T): T {
  const store = useBoardStore();
  return useSyncExternalStore(store.subscribe, () => select(store.getState()));
}

export function useFlowRead(): FlowRead {
  const board = useBoard((s) => s.board);
  const flow = useBoard((s) => s.flow);
  return useMemo(() => flowRead({ board, flow }), [board, flow]);
}
