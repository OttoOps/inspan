import { CSRF_HEADER } from "./csrf";
import { ApiError, errorMessage, isAuthRefusal, isCsrfRefusal } from "./errors";

export type Method = "GET" | "POST" | "PUT" | "DELETE";

export interface HttpClientOptions {
  csrf: string;
  loopback: boolean;
  fetch?: typeof fetch;
  onAuthFailure?: (error: ApiError) => void;
}

export interface RequestOptions {
  signal?: AbortSignal;
  body?: unknown;
  rawBody?: string;
  bytes?: Uint8Array;
  csrf?: boolean;
  headers?: Record<string, string>;
}

export interface HttpClient {
  request<T>(method: Method, path: string, options?: RequestOptions): Promise<T>;
  get<T>(path: string, options?: RequestOptions): Promise<T>;
  readonly loopback: boolean;
}

function isAbort(e: unknown): boolean {
  const name = (e as { name?: unknown } | null)?.name;
  return name === "AbortError" || name === "TimeoutError";
}

export function createHttpClient(options: HttpClientOptions): HttpClient {
  const doFetch = options.fetch ?? ((input: RequestInfo | URL, init?: RequestInit) => fetch(input, init));

  async function request<T>(method: Method, path: string, opts: RequestOptions = {}): Promise<T> {
    const mutation = method !== "GET";
    const guarded = mutation || opts.csrf === true;
    const headers: Record<string, string> = { ...opts.headers, Accept: "application/json" };
    let body: BodyInit | undefined;
    if (guarded) headers[CSRF_HEADER] = options.csrf;
    if (mutation) {
      if (opts.bytes !== undefined) {
        headers["Content-Type"] = "application/octet-stream";
        body = opts.bytes as Uint8Array<ArrayBuffer>;
      } else if (opts.rawBody !== undefined || opts.body !== undefined) {
        headers["Content-Type"] = "application/json";
        body = opts.rawBody ?? JSON.stringify(opts.body);
      }
    }
    const init: RequestInit = { method, headers, credentials: "same-origin", cache: "no-store" };
    if (body !== undefined) init.body = body;
    if (opts.signal) init.signal = opts.signal;

    let res: Response;
    try {
      res = await doFetch(path, init);
    } catch (e) {
      if (isAbort(e)) throw e;
      throw new ApiError("network", "The board could not reach inspan.", 0, null);
    }

    let text: string;
    try {
      text = await res.text();
    } catch (e) {
      if (isAbort(e)) throw e;
      throw new ApiError("network", "The board could not reach inspan.", 0, null);
    }
    let data: unknown = null;
    let parsed = true;
    if (text) {
      try {
        data = JSON.parse(text);
      } catch {
        parsed = false;
      }
    }

    if (!res.ok) {
      const message = errorMessage(res.status, data);
      if (isAuthRefusal(res.status, data, guarded, options.loopback)) {
        const err = new ApiError("auth", message, res.status, data);
        options.onAuthFailure?.(err);
        throw err;
      }
      const kind = isCsrfRefusal(res.status, data) ? "csrf" : "http";
      throw new ApiError(kind, message, res.status, data);
    }
    if (!parsed) throw new ApiError("parse", `inspan sent a reply that is not JSON for ${path}.`, res.status, text);
    return data as T;
  }

  return {
    request,
    get: <T>(path: string, opts?: RequestOptions) => request<T>("GET", path, opts),
    loopback: options.loopback,
  };
}
