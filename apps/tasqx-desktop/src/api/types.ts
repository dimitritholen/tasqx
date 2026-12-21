/**
 * The result shapes of the six read methods the dashboard uses, spelled the
 * way crates/tasqx-core answers them (crates/tasqx-core/src/docs.rs is the
 * field list; DESIGN.md §2 is the contract). Nothing here is reshaped or
 * renamed: a field that arrives as `short_id` stays `short_id`, so a response
 * can be read against the API reference without a translation table.
 */

/** The statuses a writer of this build can produce. */
export const TASK_STATUSES = ['backlog', 'pending', 'active', 'done', 'cancelled'] as const;

export type TaskStatus = (typeof TASK_STATUSES)[number];

export type Priority = 'H' | 'M' | 'L';

/**
 * One row of `task.list` with the default field set. `status` is a plain
 * string rather than TaskStatus: a store an older import wrote can carry text
 * this build does not recognize, and the row still has to render.
 */
export interface TaskRow {
  id: string;
  short_id: number;
  title: string;
  status: string;
  priority: Priority | null;
  project: string | null;
  due: string | null;
  scheduled: string | null;
  wait: string | null;
  estimate: string | null;
  tracked: string;
  active_since: string | null;
  recurrence: string | null;
  remind: string | null;
  urgency: number;
  tags: string[];
  created: string;
  modified: string;
  completed: string | null;
  budget_tokens: number | null;
  _rev: number;
  blocked: boolean;
  /** Only when `fields` named it; `task.get` always carries it. */
  depends_on?: number[];
}

export interface TaskListResult {
  count: number;
  total: number;
  next_offset: number | null;
  store_empty: boolean;
  tasks: TaskRow[];
}

/** One acceptance criterion (D138) — a claim tasqx stores and never runs. */
export interface Check {
  id: string;
  body: string;
  state: 'open' | 'passed' | 'failed';
  evidence: string | null;
  position: number;
  created: string;
  modified: string;
}

/** A branch, PR or merge commit `git.event` recorded on a task (D239). */
export interface GitRef {
  id: string;
  kind: 'branch' | 'pr' | 'commit';
  /** The branch name, the PR's URL or the sha. */
  ref: string;
  state: 'open' | 'closed' | 'merged';
  created: string;
  modified: string;
  /** `git.event`'s bookkeeping: the fact its last note stated. */
  noted: string | null;
}

export interface Annotation {
  id: string;
  body: string;
  created: string;
  /** D148's cut markers, present only on a body the response truncated. */
  body_bytes?: number;
  body_truncated?: boolean;
}

/** What `annotation.remove` left behind (D113): the id and the instant. */
export interface Tombstone {
  id: string;
  removed: string;
}

/** An open prerequisite, named rather than counted. */
export interface Blocker {
  short_id: number;
  title: string;
}

/** `task.get`: the row plus everything the inspector shows beside it. */
export interface TaskDetail extends TaskRow {
  depends_on: number[];
  blocks: number[];
  unmet_blockers: Blocker[];
  annotations: Annotation[];
  annotations_total: number;
  annotations_offset: number;
  annotations_next_offset: number | null;
  annotations_removed: Tombstone[];
  checks: Check[];
  /** Absent from a daemon older than D239. */
  git_refs?: GitRef[];
  /** Token measurements; #691 renders the gauge below, not the rows. */
  tokens: unknown[];
  fresh_tokens: number;
  over: boolean | null;
  /** D236: the live claim's holder and expiry; null (or absent, from an older core) when none. */
  claimed_by?: string | null;
  claim_expires?: string | null;
}

export interface Project {
  id: string;
  name: string;
  description: string | null;
  archived: boolean;
  default: boolean;
}

export interface ProjectListResult {
  count: number;
  store_empty: boolean;
  projects: Project[];
}

/**
 * One group of `report.summary`. The key column is NAMED by `group_by`, so
 * exactly one of `status`, `project` and `priority` is present; the metric
 * columns beyond `count` appear only when `metrics` asked for them.
 */
export interface SummaryGroup {
  status?: string;
  project?: string;
  priority?: string;
  count: number;
  overdue?: number;
  est_total?: string;
  tracked_total?: string;
}

export interface Summary {
  groups: SummaryGroup[];
  generated: string;
  filter: string;
  all: boolean;
  store_empty: boolean;
}

export interface EventRow {
  id: string;
  entity: string;
  entity_id: string;
  op: string;
  payload: Record<string, unknown> | null;
  ts: string;
  actor: string | null;
}

export interface EventListResult {
  count: number;
  events: EventRow[];
}

/** One `memory.search` hit — a doc or an annotation, excerpt only (D160). */
export interface MemoryHit {
  id: string;
  kind: 'doc' | 'annotation';
  title: string;
  source: string | null;
  snippet: string;
  rank: number;
  /** For a doc hit; null on an annotation hit, which has no such flag. */
  standing: boolean | null;
  project: string | null;
  stale: boolean | null;
  /** A doc's modified, an annotation's created (D219). Absent on a daemon older than that. */
  modified?: string;
}

export interface MemorySearchResult {
  count: number;
  total: number;
  has_more: boolean;
  hits: MemoryHit[];
  matched: string;
}

/** One row of the `memory.list` browser: recency metadata and a preview. */
export interface MemoryListRow {
  id: string;
  title: string;
  source: string | null;
  project: string | null;
  created: string;
  modified: string;
  _rev: number;
  body_preview: string;
  body_truncated: boolean;
  standing: boolean;
}

export interface MemoryListResult {
  count: number;
  total: number;
  next_offset: number | null;
  docs: MemoryListRow[];
}

/** `memory.get`'s whole doc, the same row `store.export` answers with. */
export interface MemoryDoc {
  id: string;
  source: string | null;
  title: string;
  body: string;
  created: string;
  modified: string;
  project: string | null;
  _rev: number;
  standing: boolean;
  origin_path: string | null;
  origin_mtime: number | null;
  origin_size: number | null;
}

/** One quick-capture note (D241): `note.add`/`.get`/`.update`'s answer and `note.list`'s row. */
export interface Note {
  id: string;
  short_id: number;
  body: string;
  project: string | null;
  status: 'open' | 'archived';
  /** `task:<uuid>` or `memory:<uuid>` once promoted; terminal. */
  promoted_to: string | null;
  created: string;
  modified: string;
  _rev: number;
  /** Derived on read: the body holds an `http://` or `https://` link. */
  has_links: boolean;
  promoted_task_short_id: number | null;
}

export interface NoteListResult {
  count: number;
  total: number;
  next_offset: number | null;
  notes: Note[];
}

export interface NoteRemoveResult {
  id: string;
  short_id: number;
  removed: boolean;
}

/** The task `note.promote {to: task}` made. */
export interface NotePromotedTask {
  id: string;
  short_id: number;
  title: string;
  status: string;
  project: string | null;
}

/** The memory doc `note.promote {to: memory}` made. */
export interface NotePromotedDoc {
  id: string;
  title: string;
  project: string | null;
  standing: boolean;
  created: string;
}

export interface NotePromoteResult {
  note: Note;
  task?: NotePromotedTask;
  doc?: NotePromotedDoc;
}

/** One explicit cross-entity link (D160); `link.list`'s row. */
export interface Link {
  id: string;
  from: string;
  to: string;
  relation: string;
  metadata: Record<string, unknown> | null;
  created_at: string;
}

export interface LinkListResult {
  count: number;
  total: number;
  next_offset: number | null;
  links: Link[];
}

/** `link.add`'s answer: the link, plus whether this call is what created it. */
export interface LinkAddResult extends Link {
  created: boolean;
}

/** The fixed relation registry `link.add` accepts (D160). */
export const LINK_RELATIONS = ['references', 'supersedes', 'implements_decision', 'derived_from', 'contradicts', 'duplicates', 'pins'] as const;

/** The four kinds of node `graph.query` projects. */
export const GRAPH_NODE_TYPES = ['task', 'memory', 'annotation', 'project'] as const;

export type GraphNodeType = (typeof GRAPH_NODE_TYPES)[number];

/** One node of a `graph.query` projection; `id` is `<type>:<uuid>`. */
export interface GraphNodeRow {
  id: string;
  type: GraphNodeType;
  label: string;
  summary: string | null;
  project: string | null;
  status: string | null;
  modified: string | null;
  short_id: number | null;
  /** The owning task's node id, on an annotation and nothing else. */
  task: string | null;
}

/** One edge; `confidence` is null on a structural edge — a stored fact has none. */
export interface GraphEdgeRow {
  id: string;
  from: string;
  to: string;
  relation: string;
  kind: 'structural' | 'inferred';
  confidence: number | null;
  source: string;
}

export interface GraphQueryResult {
  /** Null on a whole-store `select`. */
  root: string | null;
  depth: number;
  /** The whole-store set asked for, or null on a walk from a root. */
  select: string | null;
  nodes: GraphNodeRow[];
  edges: GraphEdgeRow[];
  node_count: number;
  edge_count: number;
  truncated: boolean;
  omitted_nodes: number;
  omitted_edges: number;
  include_inferred: boolean;
}
