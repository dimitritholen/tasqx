import type { ApiClient } from '../api/client';
import { ApiError, toApiError } from '../api/envelope';
import type { GraphEdgeRow, GraphQueryResult, LinkAddResult, MemoryDoc, TaskDetail } from '../api/types';
import { graphDataOf, graphQueryParams, mergeGraphData, promoteInGraphData, requestKey, samePicture } from './graph';
import type { GraphData, GraphPins, GraphRequest } from './graph';
import { splitNodeId } from './nodeId';
import type { DashboardState, GraphSelection } from './store';

/** What the open graph reads and changes of the store. */
export interface GraphHost {
  read: () => DashboardState;
  client: () => ApiClient | null;
  set: (patch: Partial<DashboardState>) => void;
}

/** What was read again and is not shown: a newer neighbourhood, or why there is none. */
export type GraphNews = { data: GraphData; error: null } | { data: GraphData | null; error: ApiError } | null;

const ask = (client: ApiClient, request: GraphRequest) => client.request<GraphQueryResult>('graph.query', graphQueryParams(request));
/** One step out from a node, with the filters of the neighbourhood it is in. */
const hop = (request: GraphRequest, id: string): GraphRequest => ({ ...request, root: id, select: null, depth: 1 });

/**
 * The neighbourhood on the Graph screen: what loads it, what grows it and how
 * it follows the daemon (D350). An event reads it again, expansions included,
 * one read at a time. A newer answer replaces the drawing in place, unless the
 * reader is moving it or has something selected: then it waits in `graphNews`
 * until they ask for it.
 */
export class OpenGraph {
  /** Bumped by every load; an answer to the neighbourhood before it is dropped. */
  private epoch = 0;
  /** The nodes that were expanded, in order: a read of the whole asks for them too. */
  private hops: readonly string[] = [];
  /** Something changed since the last read of the whole left. */
  private stale = false;
  /** Another neighbourhood is on its way. */
  private loading = false;
  private reading = false;
  /** The canvas is dragged, panned or zoomed right now. */
  private moving = false;
  /** The reader asked for what is new, so a selection does not hold it back. */
  private wanted = false;

  constructor(private readonly host: GraphHost) {}

  /** Another store is open (D336): nothing on its way lands. */
  forget(): void {
    this.epoch += 1;
    this.hops = [];
    this.stale = false;
    this.loading = false;
  }

  /** Show `request`: what is on screen for it is read again, another neighbourhood is loaded. `wanted` as in `refresh`. */
  open(request: GraphRequest, wanted: boolean): void {
    const { graph, graphRequest } = this.host.read();
    const same = graphRequest !== null && requestKey(graphRequest) === requestKey(request);
    if (same && this.loading) return;
    if (same && this.isDrawn()) void this.refresh(wanted);
    else void this.load(request, same && graph.error !== null ? { pins: this.host.read().graphPins } : {});
  }

  /**
   * Open a fresh neighbourhood: one `graph.query`, replacing what was loaded.
   * Pins and selection belong to the old graph unless the caller keeps them.
   */
  async load(request: GraphRequest, keep: { pins?: GraphPins } = {}): Promise<void> {
    this.forget();
    this.loading = true;
    const epoch = this.epoch;
    this.host.set({ graphRequest: request, graphSelection: null, graphPins: keep.pins ?? {}, graphNews: null });
    this.slice({ loading: true, error: null });
    try {
      const result = await ask(this.client(), request);
      if (epoch !== this.epoch) return;
      this.loading = false;
      this.slice({ data: graphDataOf(result), loading: false });
    } catch (err) {
      if (epoch !== this.epoch) return;
      this.loading = false;
      this.slice({ loading: false, error: toApiError(err) });
    }
    // An event came while it was out: the answer may be from before it.
    if (this.stale) void this.refresh();
  }

  /** Re-query one hop from a node, with the current request's filters, and merge. */
  async expand(id: string): Promise<void> {
    const { graphRequest: request, graph } = this.host.read();
    if (request === null || graph.data === null) return;
    const epoch = this.epoch;
    // Before it lands, so a read of the whole that leaves now has it too, and after a failure one tried again.
    this.hops = [...this.hops.filter((other) => other !== id), id];
    this.slice({ loading: true });
    try {
      const result = await ask(this.client(), hop(request, id));
      const current = this.host.read().graph.data;
      if (epoch !== this.epoch || current === null) return;
      this.slice({ data: mergeGraphData(current, result), loading: false });
      if (this.host.read().graphNews === null) return;
      // What waited was read without this hop.
      this.host.set({ graphNews: null });
      void this.refresh();
    } catch (err) {
      if (epoch !== this.epoch) return;
      this.slice({ loading: false });
      this.host.set({ graphNews: { data: this.host.read().graphNews?.data ?? null, error: toApiError(err) } });
    }
  }

  /**
   * Read the whole again, behind the screen. `wanted` when the reader asked.
   * One read is in flight at a time and one more covers all that comes while
   * it is; a load on its way is followed by one.
   */
  async refresh(wanted = false): Promise<void> {
    this.stale = true;
    this.wanted ||= wanted;
    if (this.reading) return;
    this.reading = true;
    while (this.stale && this.isDrawn()) await this.readAgain();
    this.reading = false;
  }

  /** The canvas moves, or came to rest: what waited for that is shown. */
  move(moving: boolean): void {
    this.moving = moving;
    this.settle();
  }

  select(selection: GraphSelection): void {
    this.host.set({ graphSelection: selection });
    this.settle();
  }

  /** The reader wants what waits: it is there already, or is asked for again. */
  show(): void {
    const { graphNews } = this.host.read();
    if (graphNews === null) return;
    if (graphNews.error === null) this.draw(graphNews.data);
    else void this.refresh(true);
  }

  /** A neighbourhood is on screen and no load of another is on its way. */
  private isDrawn(): boolean {
    const { graph, graphRequest } = this.host.read();
    return graph.data !== null && graph.error === null && graphRequest !== null && !this.loading;
  }

  private async readAgain(): Promise<void> {
    this.stale = false;
    const [epoch, hops] = [this.epoch, this.hops];
    try {
      const data = await this.whole(hops);
      if (epoch !== this.epoch) return;
      if (hops === this.hops) this.land(data);
      else this.stale = true;
    } catch (err) {
      if (epoch === this.epoch) this.host.set({ graphNews: { data: null, error: toApiError(err) } });
    }
    this.wanted = false;
  }

  private async whole(hops: readonly string[]): Promise<GraphData> {
    const request = this.host.read().graphRequest!;
    const client = this.client();
    let data = graphDataOf(await ask(client, request));
    for (const id of hops) {
      // One that left the neighbourhood is not expanded any more.
      if (data.nodes.some((node) => node.id === id)) data = mergeGraphData(data, await ask(client, hop(request, id)));
    }
    return data;
  }

  private land(data: GraphData): void {
    const shown = this.host.read().graph.data;
    if (!this.isHeld() || (shown !== null && samePicture(shown, data))) this.draw(data);
    else this.host.set({ graphNews: { data, error: null } });
  }

  private isHeld(): boolean {
    return this.moving || (this.host.read().graphSelection !== null && !this.wanted);
  }

  private settle(): void {
    const { graphNews } = this.host.read();
    if (graphNews?.error === null && !this.isHeld()) this.draw(graphNews.data);
  }

  private draw(data: GraphData): void {
    this.host.set({ graphNews: null });
    this.slice({ data: { ...data, inPlace: true } });
  }

  /** Centre the camera on a node, and select it. */
  focus(id: string): void {
    this.host.set({ graphSelection: { kind: 'node', id }, graphFocus: { id, seq: (this.host.read().graphFocus?.seq ?? 0) + 1 } });
  }

  /** Pin where the node stands now, or unpin. */
  togglePin(id: string): void {
    const pins = { ...this.host.read().graphPins };
    if (id in pins) delete pins[id];
    else pins[id] = null;
    this.host.set({ graphPins: pins });
  }

  /**
   * Promote an inferred edge to an explicit link (D160): `link.add` with the
   * `from` endpoint's last-read `_rev` as `expected_rev` where that endpoint
   * has one (a task or a memory doc), read immediately before so a stale page
   * cannot write over a concurrent change. The inferred edge is replaced by
   * the structural one the server now stores. Throws the API's error as-is.
   */
  async promote(edgeId: string, relation: string): Promise<LinkAddResult> {
    const client = this.client();
    const edge = this.host.read().graph.data?.edges.find((candidate) => candidate.id === edgeId);
    if (edge === undefined || edge.kind !== 'inferred') {
      throw new ApiError('bad_request', `desktop client: ${edgeId} is not an inferred edge on screen`);
    }
    const rev = await this.nodeRev(client, edge.from);
    const link = await client.request<LinkAddResult>('link.add', {
      from: edge.from,
      to: edge.to,
      relation,
      ...(rev !== null && client.supportsParam('link.add', 'expected_rev') ? { expected_rev: rev } : {}),
    });
    const structural: GraphEdgeRow = {
      id: `link:${link.id}`,
      from: link.from,
      to: link.to,
      relation: link.relation,
      kind: 'structural',
      confidence: null,
      source: 'links',
    };
    const { graph } = this.host.read();
    if (graph.data !== null) {
      this.host.set({
        graph: { ...graph, data: promoteInGraphData(graph.data, edgeId, structural) },
        graphSelection: { kind: 'edge', id: structural.id },
      });
    }
    return link;
  }

  /** The `_rev` of a task or memory node, or null for a kind that carries none. */
  private async nodeRev(client: ApiClient, nodeId: string): Promise<number | null> {
    const [type, id] = splitNodeId(nodeId);
    if (type === 'task') {
      return (await client.request<TaskDetail>('task.get', { ref: id, annotations_limit: 1 }))._rev;
    }
    if (type === 'memory') return (await client.request<MemoryDoc>('memory.get', { id }))._rev;
    return null;
  }

  private client(): ApiClient {
    const client = this.host.client();
    if (client === null) throw new ApiError('transport_unavailable', 'transport unavailable: not connected');
    return client;
  }

  private slice(patch: Partial<DashboardState['graph']>): void {
    this.host.set({ graph: { ...this.host.read().graph, ...patch } });
  }
}
