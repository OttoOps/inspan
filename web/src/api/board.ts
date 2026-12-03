import type { BoardState } from "./generated/BoardState";
import type { FlowView } from "./generated/FlowView";
import type { PlacedCard } from "./generated/PlacedCard";
import type { UsageStats } from "./generated/UsageStats";
import type { HttpClient, RequestOptions } from "./http";

export type UsageWindow = "1h" | "24h" | "7d" | "all";

export interface CardReply {
  text: string;
}

export function cardInstance(card: Pick<PlacedCard, "at" | "ticket" | "handle" | "token">): string {
  return [card.at, card.ticket ?? "", card.handle ?? "", card.token].join("|");
}

export interface BoardApi {
  state(options?: RequestOptions): Promise<BoardState>;
  flow(options?: RequestOptions): Promise<FlowView>;
  usageStats(window?: UsageWindow, options?: RequestOptions): Promise<UsageStats>;
  answerCard(card: PlacedCard, reply: CardReply): Promise<unknown>;
  dismissCard(card: PlacedCard): Promise<unknown>;
}

export function createBoardApi(http: HttpClient): BoardApi {
  const cardPath = (id: string, action: "answer" | "dismiss") => `/api/cards/${encodeURIComponent(id)}/${action}`;
  return {
    state: (options) => http.get<BoardState>("/api/state", options),
    flow: (options) => http.get<FlowView>("/api/flow", options),
    usageStats: (window = "24h", options) =>
      http.get<UsageStats>(`/api/usage-stats?window=${encodeURIComponent(window)}`, options),
    answerCard: (card, reply) =>
      http.request("POST", cardPath(card.id, "answer"), { body: { text: reply.text, at: card.at, token: card.token } }),
    dismissCard: (card) => http.request("POST", cardPath(card.id, "dismiss"), { body: { at: card.at, token: card.token } }),
  };
}
