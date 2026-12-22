export interface EventRow {
  id: string;
  entity: string;
  entity_id: string;
  op: string;
  payload: Record<string, unknown> | null;
  ts: string;
  actor: string | null;
  /** What it found its task as and left it as, where it changed that: asked for with `statuses` (D369). */
  status_before?: string | null;
  status_after?: string | null;
}

export interface EventListResult {
  count: number;
  events: EventRow[];
}
