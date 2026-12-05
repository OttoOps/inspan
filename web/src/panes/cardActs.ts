export type CardAct = { kind: "answer"; text: string } | { kind: "reply" };

type Handler = (act: CardAct) => void;

const handlers = new Map<string, Handler>();

export function onCardAct(key: string, fn: Handler): () => void {
  handlers.set(key, fn);
  return () => {
    if (handlers.get(key) === fn) handlers.delete(key);
  };
}

export function cardAct(key: string, act: CardAct): boolean {
  const fn = handlers.get(key);
  if (!fn) return false;
  fn(act);
  return true;
}
