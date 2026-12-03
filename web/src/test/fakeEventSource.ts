import type { EventSourceFactory, EventSourceLike } from "../store/eventSource";

export class FakeEventSource implements EventSourceLike {
  onerror: ((event: Event) => void) | null = null;
  closed = false;
  private readonly listeners = new Map<string, ((event: MessageEvent<string>) => void)[]>();

  constructor(readonly url: string) {}

  addEventListener(type: string, listener: (event: MessageEvent<string>) => void): void {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), listener]);
  }

  close(): void {
    this.closed = true;
  }

  emit(type: string, data: unknown): void {
    const event = new MessageEvent<string>(type, { data: typeof data === "string" ? data : JSON.stringify(data) });
    for (const listener of this.listeners.get(type) ?? []) listener(event);
  }

  fail(): void {
    this.onerror?.(new Event("error"));
  }
}

export function fakeEventSources(): { factory: EventSourceFactory; opened: FakeEventSource[]; last(): FakeEventSource } {
  const opened: FakeEventSource[] = [];
  return {
    opened,
    factory: (url) => {
      const es = new FakeEventSource(url);
      opened.push(es);
      return es;
    },
    last: () => {
      const es = opened.at(-1);
      if (!es) throw new Error("no event source was opened");
      return es;
    },
  };
}
