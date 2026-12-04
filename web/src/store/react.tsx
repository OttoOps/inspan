import { createContext, useContext, useSyncExternalStore, type ReactNode } from "react";
import type { BoardStore, BoardStoreState } from "./store";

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
