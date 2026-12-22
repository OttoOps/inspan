import { Children, createContext, isValidElement, useCallback, useContext, useEffect, useLayoutEffect, useMemo, useReducer, useRef, type ComponentPropsWithoutRef, type ReactElement, type ReactNode, type RefObject } from "react";
import { LEAVING, useLeaving } from "./leaving";

interface Place {
  leaving: boolean;
  layer: { current: HTMLElement | null };
}

const PlaceContext = createContext<Place | null>(null);

export function useExit(layer: RefObject<HTMLElement | null>): typeof LEAVING | null {
  const place = useContext(PlaceContext);
  useLayoutEffect(() => {
    if (place) place.layer.current = layer.current;
  });
  return place?.leaving ? LEAVING : null;
}

type LayerProps = ComponentPropsWithoutRef<"div"> & { as?: "div" | "section" | "ol"; ref?: RefObject<HTMLDivElement | null> };

export function Layer({ as = "div", ref, ...rest }: LayerProps) {
  const own = useRef<HTMLDivElement>(null);
  const el = ref ?? own;
  const exit = useExit(el);
  const Tag = as as "div";
  return <Tag ref={el} {...rest} {...exit} />;
}

function Stay({ id, here, onGone, children }: { id: string; here: boolean; onGone: (id: string) => void; children: ReactNode }) {
  const layer = useRef<HTMLElement | null>(null);
  const leaving = useLeaving(here, layer, { refocus: false });
  const gone = !here && !leaving;
  useEffect(() => {
    if (gone) onGone(id);
  }, [gone, id, onGone]);
  const place = useMemo(() => ({ leaving, layer }), [leaving]);
  return gone ? null : <PlaceContext value={place}>{children}</PlaceContext>;
}

function withLeft(last: readonly ReactElement[], now: readonly ReactElement[]): ReactElement[] {
  const all = [...now];
  last.forEach((el, i) => {
    if (all.some((x) => x.key === el.key)) return;
    const before = last[i - 1];
    all.splice(before ? all.findIndex((x) => x.key === before.key) + 1 : 0, 0, el);
  });
  return all;
}

export function Exits({ children, box }: { children: ReactNode; box?: (items: ReactNode) => ReactNode }) {
  const last = useRef<ReactElement[]>([]);
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const now = Children.toArray(children).filter((x): x is ReactElement => isValidElement(x));
  const here = new Set(now.map((el) => el.key));
  const all = withLeft(last.current, now);
  useLayoutEffect(() => {
    last.current = all;
  });
  const drop = useCallback((id: string) => {
    last.current = last.current.filter((el) => el.key !== id);
    redraw();
  }, []);
  const items = all.map((el) => (
    <Stay key={el.key} id={String(el.key)} here={here.has(el.key)} onGone={drop}>
      {el}
    </Stay>
  ));
  return items.length && box ? box(items) : items;
}
