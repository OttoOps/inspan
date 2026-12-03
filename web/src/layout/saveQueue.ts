import type { Bucket, BucketSave, LayoutClient } from "../api/layouts";

export type SaveResult = { ok: true } | { ok: false; error: unknown };

interface Lane {
  running: boolean;
  writes: number;
  failure: unknown;
  unread: boolean;
  watchers: Set<(result: SaveResult) => void>;
  next: { save: BucketSave; waiters: ((result: SaveResult) => void)[] } | null;
}

export class SaveQueue {
  private readonly lanes = new Map<Bucket, Lane>();

  constructor(private readonly client: LayoutClient) {}

  save(bucket: Bucket, save: BucketSave): Promise<SaveResult> {
    const lane = this.lane(bucket);
    lane.writes += 1;
    return new Promise((resolve) => {
      if (lane.next) {
        lane.next.save = save;
        lane.next.waiters.push(resolve);
      } else {
        lane.next = { save, waiters: [resolve] };
      }
      void this.pump(bucket, lane);
    });
  }

  private lane(bucket: Bucket): Lane {
    let lane = this.lanes.get(bucket);
    if (!lane) {
      lane = { running: false, writes: 0, failure: null, unread: false, watchers: new Set(), next: null };
      this.lanes.set(bucket, lane);
    }
    return lane;
  }

  watch(bucket: Bucket, watcher: (result: SaveResult) => void): () => void {
    const lane = this.lane(bucket);
    lane.watchers.add(watcher);
    return () => lane.watchers.delete(watcher);
  }

  unread(bucket: Bucket): boolean {
    return this.lanes.get(bucket)?.unread ?? false;
  }

  confirm(bucket: Bucket): void {
    const lane = this.lanes.get(bucket);
    if (lane && !this.pending(bucket)) lane.unread = false;
  }

  failure(bucket: Bucket): unknown {
    return this.lanes.get(bucket)?.failure ?? null;
  }

  writes(bucket: Bucket): number {
    return this.lanes.get(bucket)?.writes ?? 0;
  }

  pending(bucket: Bucket): boolean {
    const lane = this.lanes.get(bucket);
    return lane !== undefined && (lane.running || lane.next !== null);
  }

  private async pump(bucket: Bucket, lane: Lane): Promise<void> {
    if (lane.running) return;
    lane.running = true;
    while (lane.next) {
      const { save, waiters } = lane.next;
      lane.next = null;
      let result: SaveResult;
      try {
        await this.client.saveBucket(bucket, save);
        result = { ok: true };
      } catch (error) {
        result = { ok: false, error };
      }
      if (!lane.next) lane.running = false;
      lane.failure = result.ok ? null : result.error;
      if (result.ok) lane.unread = true;
      for (const watcher of [...lane.watchers]) watcher(result);
      for (const waiter of waiters) waiter(result);
      if (!lane.running) return;
    }
    lane.running = false;
  }
}

const queues = new WeakMap<LayoutClient, SaveQueue>();

export function saveQueueFor(client: LayoutClient): SaveQueue {
  let queue = queues.get(client);
  if (!queue) {
    queue = new SaveQueue(client);
    queues.set(client, queue);
  }
  return queue;
}
