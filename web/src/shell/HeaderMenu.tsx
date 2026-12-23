import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode, type RefObject } from "react";
import { createPortal } from "react-dom";
import { Exits, Layer } from "../layout/Exits";
import { IconButton } from "../layout/IconButton";
import { Icon, type IconName } from "../layout/icons";
import { Keys } from "./Keys";
import { singleKey } from "./keys";
import { menuNav, placeMenu, useMenuDismiss } from "./RowMenu";
import "./rowMenu.css";

export interface HeaderItem {
  id: string;
  label: string;
  description?: string;
  name?: string;
  icon: IconName;
  keys?: string;
  checked?: boolean;
  disabled?: boolean;
  hint?: string;
  dialog?: boolean;
  run: () => void;
}

export type HeaderEntry = HeaderItem | "sep" | null | undefined | false;

const ITEM = '[role^="menuitem"]';
const GAP = 4;

function pressed(keys: string, e: KeyboardEvent): boolean {
  if (!singleKey(e.nativeEvent)) return false;
  return keys.startsWith("Shift+") ? e.key === keys.slice(6) : e.key === keys;
}

function tidy(entries: readonly HeaderEntry[]): (HeaderItem | "sep")[] {
  const out: (HeaderItem | "sep")[] = [];
  for (const it of entries) {
    if (!it) continue;
    if (it === "sep" && (!out.length || out[out.length - 1] === "sep")) continue;
    out.push(it);
  }
  while (out[out.length - 1] === "sep") out.pop();
  return out;
}

export function HeaderMenu({ items, button, children }: { items: readonly HeaderEntry[]; button: RefObject<HTMLButtonElement | null>; children?: ReactNode }) {
  const [open, setOpen] = useState<"first" | "last" | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const id = useId();
  const shown = tidy(items);

  const close = useCallback(
    (back: boolean) => {
      setOpen(null);
      if (back) button.current?.focus();
    },
    [button],
  );

  const place = useCallback(() => {
    const el = box.current;
    const from = button.current;
    if (!el || !from) return;
    const r = from.getBoundingClientRect();
    placeMenu(el, { x: r.right - el.offsetWidth, y: r.bottom + GAP, above: r.top - GAP, from: r.left + r.width / 2 });
  }, [button]);

  const land = useCallback((at: "first" | "last") => {
    const all = [...(box.current?.querySelectorAll<HTMLElement>(`${ITEM}:not([aria-disabled="true"])`) ?? [])];
    (at === "last" ? all[all.length - 1] : all[0])?.focus();
  }, []);

  useLayoutEffect(() => {
    if (!open) return;
    place();
    land(open);
  }, [open, place, land]);

  useLayoutEffect(() => {
    const active = document.activeElement;
    if (open && box.current && !box.current.contains(active) && active !== button.current) close(true);
  });

  const held = useRef(false);
  useEffect(() => {
    const down = (e: globalThis.KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (!e.repeat) held.current = false;
      const t = e.target instanceof Node ? e.target : null;
      const mine = !!open && !!t && (!!box.current?.contains(t) || !!button.current?.contains(t));
      if (!mine && !held.current) return;
      e.preventDefault();
      e.stopPropagation();
      held.current = true;
      if (mine) close(true);
    };
    const up = (e: globalThis.KeyboardEvent) => {
      if (e.key === "Escape") held.current = false;
    };
    window.addEventListener("keydown", down, true);
    window.addEventListener("keyup", up, true);
    return () => {
      window.removeEventListener("keydown", down, true);
      window.removeEventListener("keyup", up, true);
    };
  }, [open, close, button]);

  useMenuDismiss(!!open, (t) => t instanceof Node && (!!box.current?.contains(t) || !!button.current?.contains(t)), close, place);

  const run = (it: HeaderItem) => {
    if (it.disabled) return;
    close(true);
    it.run();
  };

  const key = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === "Tab") return close(true);
    const hit = shown.find((it): it is HeaderItem => it !== "sep" && !!it.keys && !it.disabled && pressed(it.keys, e));
    if (hit) {
      e.preventDefault();
      return run(hit);
    }
    menuNav(e, box.current);
  };

  const trigger = (e: KeyboardEvent<HTMLButtonElement>) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const at = e.key === "ArrowUp" ? "last" : "first";
      if (open) land(at);
      else setOpen(at);
    }
  };

  return (
    <span className="hmenu">
      <IconButton
        ref={button}
        icon="more"
        label="Menu"
        className="hbtn ib hmenu-btn"
        aria-haspopup="menu"
        aria-expanded={!!open}
        aria-controls={open ? id : undefined}
        onKeyDown={trigger}
        onClick={() => (open ? close(true) : setOpen("first"))}
      />
      {children}
      {createPortal(
        <Exits>
          {open ? (
            <Layer key="menu" ref={box} id={id} className="rmenu hmenu-pop" role="menu" aria-label="Menu" onKeyDown={key} onContextMenu={(e) => e.preventDefault()}>
              {shown.map((it, n) => {
                if (it === "sep") return <div key={`s${n}`} className="rmenu-sep" role="separator" />;
                const check = it.checked !== undefined;
                return (
                  <button
                    key={it.id}
                    type="button"
                    className="rmenu-item hmenu-item"
                    role={check ? "menuitemcheckbox" : "menuitem"}
                    tabIndex={-1}
                    aria-label={it.name ?? it.label}
                    aria-description={it.description}
                    aria-checked={check ? it.checked : undefined}
                    aria-disabled={it.disabled || undefined}
                    aria-haspopup={it.dialog ? "dialog" : undefined}
                    aria-keyshortcuts={it.keys}
                    title={it.hint}
                    data-item={it.id}
                    onClick={() => run(it)}
                  >
                    <Icon name={it.icon} small />
                    <span className="hmenu-label">{it.label}{it.description ? <small>{it.description}</small> : null}</span>
                    {check ? <span className="hmenu-check" aria-hidden="true" /> : null}
                    {it.keys ? (
                      <span className="hmenu-keys" aria-hidden="true">
                        <Keys of={it.keys} />
                      </span>
                    ) : null}
                  </button>
                );
              })}
            </Layer>
          ) : null}
        </Exits>,
        document.body,
      )}
    </span>
  );
}
