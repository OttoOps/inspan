import { useLayoutEffect, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { Icon } from "../layout/icons";
import { sectionLabel } from "./conf";
import { destinations, searchSettings, type Destination, type SearchFeatures } from "./search";
import type { SectionField } from "./sections";

interface Props {
  input: RefObject<HTMLInputElement | null>;
  fields: readonly SectionField[];
  features: SearchFeatures;
  onPick: (item: Destination) => void;
}

export function SettingsSearch({ input, fields, features, onPick }: Props) {
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  const open = query.trim().length > 0;
  const results = open ? searchSettings(destinations(fields, features), query) : [];
  const active = Math.min(index, results.length - 1);

  useLayoutEffect(() => {
    list.current?.children[active]?.scrollIntoView?.({ block: "nearest" });
  }, [query, active]);

  function location(d: Destination): string {
    const label = sectionLabel(d.sec);
    const scope = d.sec === "browser" ? "This browser only" : d.sec === "overview" ? undefined : "Shared";
    const parts = [scope, d.sec === "browser" ? undefined : label, d.group];
    if (d.field && query.includes(".")) parts.push(d.field);
    return parts.filter((part) => part && part !== d.label).join(" / ") || "Settings section";
  }

  function change(text: string) {
    setQuery(text);
    setIndex(0);
  }

  function pick(d: Destination) {
    change("");
    onPick(d);
  }

  function keyDown(e: KeyboardEvent<HTMLInputElement>) {
    if (!query || e.nativeEvent.isComposing) return;
    if (e.key === "Escape") change("");
    else if (e.key === "Enter" && results[active]) pick(results[active]);
    else if (results.length && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
      setIndex((active + (e.key === "ArrowDown" ? 1 : -1) + results.length) % results.length);
    } else return;
    e.stopPropagation();
    e.preventDefault();
  }

  return (
    <div className="conf-search">
      <Icon name="search" />
      <input
        ref={input}
        type="text"
        role="combobox"
        placeholder="Search settings"
        aria-label="Search settings"
        aria-autocomplete="list"
        aria-expanded={open}
        aria-controls={open ? "conf-results" : undefined}
        aria-activedescendant={active >= 0 ? `conf-result-${active}` : undefined}
        autoComplete="off"
        autoCapitalize="off"
        spellCheck={false}
        value={query}
        onChange={(e) => change(e.target.value)}
        onKeyDown={keyDown}
        onBlur={() => change("")}
      />
      {query ? (
        <button
          type="button"
          aria-label="Clear search"
          tabIndex={-1}
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => { change(""); input.current?.focus(); }}
        >
          <Icon name="dismiss" />
        </button>
      ) : <kbd>/</kbd>}
      {open ? (
        <div className="conf-results">
          <ul id="conf-results" ref={list} role="listbox" aria-label="Matching settings">
            {results.map((d, i) => (
              <li
                key={i}
                id={`conf-result-${i}`}
                role="option"
                aria-selected={active === i}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => pick(d)}
              >
                <span>{d.label}</span>
                <small>{location(d)}</small>
              </li>
            ))}
          </ul>
          {!results.length && <p>No matches. Try a name or key like “undo” or “maxTickets”.</p>}
        </div>
      ) : null}
      <span className="sr" aria-live="polite">{open ? `${results.length} matching settings` : ""}</span>
    </div>
  );
}
