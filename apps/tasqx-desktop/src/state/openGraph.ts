import type { ApiClient } from '../api/client';
import { ApiError, toApiError } from '../api/envelope';
import type { GraphQueryResult, LinkAddResult } from '../api/types';
import { DEFAULT_GRAPH_FILTERS, graphDataOf, graphQueryParams, mergeGraphData, requestKey } from './graph';
import type { GraphData, GraphFilters, GraphPins, GraphRequest } from './graph';
import { samePicture } from './graphPicture';
import { promoteEdge } from './graphPromote';
import { ReadOrder } from './readOrder';
import { landed } from './slice';
import type { Steps } from './steps';
import type { DashboardState, GraphSelection } from './store';

/** What the open graph reads and changes of the store. */
export interface GraphHost {
  read: () => DashboardState;
  client: () => ApiClient | null;
  set: (patch: Partial<DashboardState>) => void;
  steps: () => Steps;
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
  /** Every load drops the reads of the neighbourhood before it; an expansion yields to a later read of the whole, which has it. */
  private readonly order = new ReadOrder();
  /** The nodes that were expanded, in order: a read of the whole asks for them too. */
  private hops: readonly string[] = [];
  /** Something changed since the last read of the whole left. */
  private stale = false;
  /** Another neighbourhood is on its way. */
  private loading = false;
  /** The reads of the whole that go on, one at a time; those of a graph that is gone hold up nobody. */
  private reading: object | null = null;
  /** The canvas is dragged, panned or zoomed right now. */
  private moving = false;
  /** The reader asked for what is new, so a selection does not hold it back. */
  private wanted = false;
  /** When the whole was last read again, for a drawing that waits before it is shown. */
  private readAt = 0;
  /** What the screen leaves out of the picture. */
  private filters = DEFAULT_GRAPH_FILTERS;

  constructor(private readonly host: GraphHost) {}

  /** Another store is open (D336): nothing on its way lands. */
  forget(): void {
    this.order.drop();
    this.hops = [];
    this.reading = null;
    this.stale = this.loading = this.wanted = false;
  }

  /** Show `request`: what is on screen for it is read again, another neighbourhood is loaded. `wanted` as in `refresh`. */
  open(request: GraphRequest, wanted: boolean): void {
    const { graph, graphRequest } = this.host.read();
    const same = graphRequest !== null && requestKey(graphRequest) === requestKey(request);
    if (same && this.loading) return;
    if (same && this.isDrawn()) void this.refresh(wanted);
    else void this.load(request, same && graph.error !== null ? { pins: this.host.read().graphPins } : {});
  }

  /** The screen is opened again, or live again: a load that is still out may be from before that, so one more read follows it. */
  catchUp(): void {
    this.stale ||= this.loading;
  }

  /** The screen is left: opened again it reads the whole anyway. */
  leave(): void {
    this.stale = false;
  }

  /**
   * Open a fresh neighbourhood: one `graph.query`, replacing what was loaded.
   * Pins and selection belong to the old graph unless the caller keeps them.
   */
  async load(request: GraphRequest, keep: { pins?: GraphPins } = {}): Promise<void> {
    this.forget();
    this.loading = true;
    const read = this.order.begin();
    this.host.set({ graphRequest: request, graphSelection: null, graphPins: keep.pins ?? {}, graphNews: null });
    this.slice({ loading: true, error: null });
    try {
      const result = await ask(this.client(), request);
      if (!this.order.land(read)) return;
      this.loading = false;
      this.slice(landed(graphDataOf(result)));
    } catch (err) {
      if (this.order.isOvertaken(read)) return;
      this.loading = false;
      this.slice({ loading: false, error: toApiError(err) });
    }
    // An event came while it was out: the answer may be from before it.
    if (this.stale) void this.refresh();
  }

  /** Re-query one hop from a node, with the current request's filters, and merge. */
  async expand(id: string): Promise<void> {
    const { graphRequest: request, graph } = this.host.read();
    // What is drawn while another neighbourhood loads is not that one's.
    if (request === null || graph.data === null || this.loading) return;
    const read = this.order.begin();
    // Before it lands, so a read of the whole that leaves now has it too, and after a failure one tried again.
    this.hops = [...this.hops.filter((other) => other !== id), id];
    this.slice({ loading: true });
    try {
      const result = await ask(this.client(), hop(request, id));
      if (this.order.isDropped(read)) return;
      const current = this.host.read().graph.data;
      if (this.order.isOvertaken(read) || current === null) return this.yielded();
      // The rest of the drawing is no newer for it, so its time stays.
      this.slice({ data: mergeGraphData(current, result), loading: false });
      if (this.host.read().graphNews === null) return;
      // What waited was read without this hop.
      this.host.set({ graphNews: null });
      void this.refresh();
    } catch (err) {
      if (this.order.isDropped(read)) return;
      if (this.order.isOvertaken(read)) return this.yielded();
      this.slice({ loading: false });
      this.host.set({ graphNews: { data: this.host.read().graphNews?.data ?? null, error: toApiError(err) } });
    }
  }

  /** A later read of the whole of this graph has the expansion. If it waits, it is shown: the reader asked for this. */
  private yielded(): void {
    this.slice({ loading: false });
    this.wanted ||= this.host.read().graphNews?.error === null;
    this.settle();
  }

  /**
   * Read the whole again, behind the screen. `wanted` when the reader asked.
   * One read is in flight at a time and one more covers all that comes while
   * it is; a load on its way is followed by one. One that failed is tried
   * again: what it asked for may be there now.
   */
  async refresh(wanted = false): Promise<void> {
    this.stale = true;
    this.wanted ||= wanted;
    if (this.reading !== null) return;
    const mine = (this.reading = {});
    while (this.reading === mine && this.stale && this.isOpen()) await this.readAgain();
    if (this.reading === mine) this.reading = null;
  }

  /** The filters on screen. What waits and is not in the picture they leave is no news. */
  filterBy(filters: GraphFilters): void {
    this.filters = filters;
    this.settle();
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

  /** A neighbourhood is on screen, and not why there is none. */
  private isDrawn(): boolean {
    const { graph } = this.host.read();
    return graph.data !== null && graph.error === null;
  }

  /** There is one to read again, drawn or not, and no load is on its way. */
  private isOpen(): boolean {
    return this.host.read().graphRequest !== null && !this.loading && (this.isDrawn() || this.host.read().graph.error !== null);
  }

  private async readAgain(): Promise<void> {
    this.stale = false;
    const [read, hops] = [this.order.begin(), this.hops];
    try {
      const data = await this.whole(hops);
      if (this.order.isOvertaken(read)) return;
      if (hops !== this.hops) this.stale = true;
      else if (this.order.land(read)) this.land(data);
    } catch (err) {
      if (this.order.isDropped(read)) return;
      this.unread(toApiError(err));
    }
    // Asked for again meanwhile, it is the next read that has it.
    if (!this.stale) this.wanted = false;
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
    this.readAt = Date.now();
    if (!this.isDrawn()) return this.slice({ data, error: null, goodAt: this.readAt });
    if (this.isHeld() && !this.isShown(data)) this.host.set({ graphNews: { data, error: null } });
    else this.draw(data);
  }

  /** Reading the whole again failed: the drawing stays, or the error where there is none. */
  private unread(error: ApiError): void {
    if (this.isDrawn()) this.host.set({ graphNews: { data: null, error } });
    else this.slice({ error });
  }

  /** Whether `data` draws what is on screen already. */
  private isShown(data: GraphData): boolean {
    const { graph, graphPins: pins } = this.host.read();
    return graph.data !== null && samePicture(graph.data, data, { filters: this.filters, pins });
  }

  private isHeld(): boolean {
    return this.moving || (this.host.read().graphSelection !== null && !this.wanted);
  }

  private settle(): void {
    const { graphNews } = this.host.read();
    if (graphNews?.error !== null || (this.isHeld() && !this.isShown(graphNews.data))) return;
    this.draw(graphNews.data);
    if (this.reading === null) this.wanted = false;
  }

  private draw(data: GraphData): void {
    this.host.set({ graphNews: null });
    this.slice({ data: { ...data, inPlace: true }, goodAt: this.readAt });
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

  /** Promote an inferred edge to an explicit link. Throws the API's error as-is. */
  promote(edgeId: string, relation: string): Promise<LinkAddResult> {
    return promoteEdge(this.host, this.client(), edgeId, relation);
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
