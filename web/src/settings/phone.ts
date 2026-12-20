import { useSyncExternalStore } from "react";
import { SHORT_TOUCH } from "../shell/useBucket";

function media(query: string) {
  const list = window.matchMedia?.(query);
  const matches = () => list?.matches ?? false;
  const subscribe = (changed: () => void) => {
    list?.addEventListener("change", changed);
    return () => list?.removeEventListener("change", changed);
  };
  return function useMedia() {
    return useSyncExternalStore(subscribe, matches);
  };
}

export const usePhone = media("(max-width: 699px)");
export const useCompactModels = media(`(max-width: 869px), ${SHORT_TOUCH}`);
