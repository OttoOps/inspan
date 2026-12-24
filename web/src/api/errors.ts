import { plain } from "../panes/markdown";

export type ApiErrorKind = "http" | "auth" | "csrf" | "network" | "parse" | "too-large";

export class ApiError extends Error {
  readonly kind: ApiErrorKind;
  readonly status: number;
  readonly data: unknown;

  constructor(kind: ApiErrorKind, message: string, status = 0, data: unknown = null) {
    super(message);
    this.name = "ApiError";
    this.kind = kind;
    this.status = status;
    this.data = data;
  }
}

export function isApiError(e: unknown): e is ApiError {
  return e instanceof ApiError;
}

function field(data: unknown, key: string): unknown {
  return data !== null && typeof data === "object" ? (data as Record<string, unknown>)[key] : undefined;
}

export function errorMessage(status: number, data: unknown): string {
  for (const key of ["error", "message", "reason"]) {
    const v = field(data, key);
    if (typeof v === "string" && v) return plain(v);
  }
  return `HTTP ${status}`;
}

export function isAuthRefusal(status: number, data: unknown, mutation: boolean, loopback: boolean): boolean {
  if (loopback) return false;
  if (status === 401) return true;
  if (status !== 403) return false;
  const auth = field(data, "auth");
  if (auth !== null && typeof auth === "object") return true;
  return !mutation;
}

export function isCsrfRefusal(status: number, data: unknown): boolean {
  return status === 403 && /X-Inspan-CSRF/i.test(errorMessage(status, data));
}
