import type { EventFrame } from './envelope';

/** What the daemon answers about sync (DESIGN.md D379, D380). */

export interface SyncPlace {
  kind: 'folder' | 'bucket';
  path?: string;
  bucket?: string;
  object_key?: string;
}

export interface SyncError {
  code: string;
  message: string;
}

/** Numbers that a sync changed here; each list is there only with something in it. */
export interface Renumbered {
  renumbered?: { id: string; from: number; to: number; title: string }[];
  notes_renumbered?: { id: string; from: number; to: number; text: string }[];
  deduplicated?: number[];
}

export interface SyncResult extends Renumbered {
  pushed: boolean;
  tasks_new: number;
  tasks_updated: number;
}

export interface SyncRunning {
  by: 'request' | 'automatic' | 'elsewhere';
  since: string | null;
}

export interface SyncEnded {
  at: string;
  by: 'request' | 'automatic';
  ok: boolean;
  result?: SyncResult;
  error?: SyncError;
}

export interface AutomaticSync {
  on: boolean;
  failed?: { at: string; since: string; tries: number; message: string; for_a_person: boolean };
}

export interface SyncStatus extends Renumbered {
  set_up: boolean;
  encrypted: boolean;
  connector: string | null;
  place: SyncPlace | null;
  synced_at: string | null;
  problem: SyncError | null;
  automatic: AutomaticSync;
  running: SyncRunning | null;
  last: SyncEnded | null;
  renumbered_at?: string;
}

/** A sync of this daemon began or ended: only who subscribes with `sync` is told. */
export const isSyncChangedEvent = (frame: EventFrame): boolean => frame.event === 'sync.changed';
