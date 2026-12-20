import { ApiError } from "./errors";
import type { BoardLayouts } from "./generated/BoardLayouts";
import type { BucketLayout } from "./generated/BucketLayout";
import type { LayoutDeleted } from "./generated/LayoutDeleted";
import type { LayoutPreset } from "./generated/LayoutPreset";
import type { LayoutSaved } from "./generated/LayoutSaved";
import type { JsonValue } from "./generated/serde_json/JsonValue";
import type { HttpClient } from "./http";

export const LAYOUT_VERSION = 1;
export const MAX_LAYOUT_BYTES = 256 * 1024;
export const BUCKETS = ["phone", "tablet", "desktop", "ultrawide"] as const;
export type Bucket = (typeof BUCKETS)[number];
export const STACKED_DISPATCH = "stacked-dispatch";
export const GLANCE_PRESET = "glance";
export const FALLBACK_PRESET = STACKED_DISPATCH;
export const BUILTIN_PRESETS = [STACKED_DISPATCH, "classic-3-column", "split-triage", GLANCE_PRESET] as const;

export const BUCKET_MAX_WIDTH: Readonly<Record<Exclude<Bucket, "ultrawide">, number>> = {
  phone: 720,
  tablet: 1120,
  desktop: 2199,
};

export function bucketFor(width: number): Bucket {
  if (width <= BUCKET_MAX_WIDTH.phone) return "phone";
  if (width <= BUCKET_MAX_WIDTH.tablet) return "tablet";
  if (width <= BUCKET_MAX_WIDTH.desktop) return "desktop";
  return "ultrawide";
}

export function defaultPresetFor(bucket: Bucket): string {
  return bucket === "phone" ? STACKED_DISPATCH : GLANCE_PRESET;
}

export function isBuiltinPreset(id: string): boolean {
  return (BUILTIN_PRESETS as readonly string[]).includes(id);
}

export interface ResolvedLayout {
  bucket: Bucket;
  preset: LayoutPreset | null;
  presetId: string;
  layout: JsonValue | null;
}

export function resolveLayout(layouts: BoardLayouts, bucket: Bucket): ResolvedLayout {
  const row = layouts.buckets.find((b) => b.bucket === bucket);
  const byId = (id: string) => layouts.presets.find((p) => p.id === id) ?? null;
  const fallback = row ? layouts.fallbackPreset : defaultPresetFor(bucket);
  const preset = (row ? byId(row.active) : null) ?? byId(fallback);
  const presetId = preset?.id ?? fallback;
  const layout = row?.layout ?? preset?.layout ?? null;
  return { bucket, preset, presetId, layout };
}

export interface BucketSave {
  preset: string;
  layout?: JsonValue | null;
}

export interface PresetSave {
  name: string;
  bucket?: Bucket | null;
  layout: JsonValue;
}

export interface LayoutClient {
  list(): Promise<BoardLayouts>;
  saveBucket(bucket: Bucket, save: BucketSave): Promise<BucketLayout>;
  savePreset(id: string, save: PresetSave): Promise<LayoutPreset>;
  remove(id: string): Promise<LayoutDeleted>;
}

function byteLength(text: string): number {
  return new TextEncoder().encode(text).length;
}

function checkSize(layout: JsonValue | null | undefined, maxBytes: number): void {
  if (layout === undefined || layout === null) return;
  const size = byteLength(JSON.stringify(layout));
  if (size > maxBytes) {
    throw new ApiError("too-large", `This layout is ${size} bytes; a saved layout is at most ${maxBytes} bytes.`, 0, { size, maxBytes });
  }
}

export function createLayoutClient(http: HttpClient, maxBytes = MAX_LAYOUT_BYTES): LayoutClient {
  const path = (id: string) => `/api/board/layouts/${encodeURIComponent(id)}`;
  const refuseBuiltin = (id: string) => {
    if (isBuiltinPreset(id)) throw new ApiError("http", `${id} is a built-in layout preset and cannot be changed.`, 403, null);
  };

  return {
    list: () => http.get<BoardLayouts>("/api/board/layouts"),

    async saveBucket(bucket, save) {
      checkSize(save.layout, maxBytes);
      const body = { version: LAYOUT_VERSION, preset: save.preset, ...(save.layout === undefined ? {} : { layout: save.layout }) };
      const saved = await http.request<LayoutSaved>("PUT", path(bucket), { body });
      if (!("bucket" in saved)) throw new ApiError("parse", `inspan saved ${bucket} as something other than a bucket.`, 0, saved);
      return saved.bucket;
    },

    async savePreset(id, save) {
      refuseBuiltin(id);
      if ((BUCKETS as readonly string[]).includes(id)) {
        throw new ApiError("http", `${id} names a viewport bucket, not a preset.`, 400, null);
      }
      checkSize(save.layout, maxBytes);
      const body = { version: LAYOUT_VERSION, name: save.name, bucket: save.bucket ?? null, layout: save.layout };
      const saved = await http.request<LayoutSaved>("PUT", path(id), { body });
      if (!("preset" in saved)) throw new ApiError("parse", `inspan saved ${id} as something other than a preset.`, 0, saved);
      return saved.preset;
    },

    async remove(id) {
      refuseBuiltin(id);
      return http.request<LayoutDeleted>("DELETE", path(id));
    },
  };
}
