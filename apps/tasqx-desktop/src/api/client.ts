import { toCapabilities } from './capabilities';
import { ApiError, maybeSaved, parseFrame, toApiError } from './envelope';
import type { Answer, Capabilities, ErrorCode, EventFrame } from './envelope';
import type { Connected, Transport } from './transport';

interface Pending {
  /** Whether it changes something: until it is answered, that may be saved or not. */
  write: boolean;
  resolve(answer: Answer<unknown>): void;
  reject(err: Error): void;
  deadline: ReturnType<typeof setTimeout>;
}

/**
 * How long a request waits for its answer, as the CLI's do (D296): an ordinary
 * one takes milliseconds; a report replays the whole store and an import reads
 * a folder.
 */
const REPLY_DEADLINE_MS = 30_000;
const REPORT_DEADLINE_MS = 600_000;

/** What works through the whole store or through a folder of files. */
const LONG = new Set(['report.summary', 'memory.import', 'memory.refresh']);

/** What only reads. Any other method, a new one too, is taken for a change: that text asks for the check. */
const READS = /^subscribe$|\.(capabilities|get|(\w+_)?list|query|search|status|steps|summary)$/;
const isRead = (method: string, params: unknown): boolean => READS.test(method) || (params as { dry_run?: unknown }).dry_run === true;

/** What a sync does is asked again on the next connection, so nobody has to check it. */
const SHOWN_AGAIN = /^sync\./;

const unanswered = (reads: boolean, limit: number): string =>
  `the daemon did not answer in ${limit / 1000} s; ${reads ? 'it may still be working on it' : 'the change may already be saved, so check before you try again'}`;

/** Hears of a change that got no answer, before whoever sent it does. */
export type LostListener = (error: ApiError, method: string, params: Record<string, unknown>, connection: string) => void;

/** Ids only have to be unique per connection; a counter per connection is. */
let connectionSeq = 0;

function toError(err: unknown): Error {
  return err instanceof Error ? err : new Error(String(err));
}

/** What a person types there is secret, so no text ever has its values (D383). */
const SECRET = new Set(['sync.setup']);

/** `event.list entity=task limit=10000`: the method and its plain values. A filter is left out: it is long, and its own error quotes it. */
const said = (method: string, params: Record<string, unknown>): string =>
  SECRET.has(method) ? method : [method, ...Object.entries(params).flatMap(([key, value]) => (key === 'filter' || typeof value === 'object' ? [] : [`${key}=${String(value)}`]))].join(' ');

/**
 * One reader (transport.onLine -> handleLine), one writer (request -> send),
 * one in-flight map keyed by id. A response is matched by its id and never by
 * arrival order, an event can never settle a request, and a response for an id
 * we are not waiting on is dropped and counted (DESIGN.md D160).
 */
export class ApiClient {
  capabilities: Capabilities | null = null;
  /** The last daemon's urgency scale: it stays while there is no connection, as what is drawn by it does (D369). */
  urgencyFull: number | null = null;
  /** Responses whose id was not in flight — a stale connection or a daemon bug. */
  droppedResponses = 0;
  /** The view is not live, so no change may leave (D307): the connection sets it, before it tells anybody. */
  paused = false;
  /** The daemon is this user's own, as far as the connect could tell: no secret goes to another (D383). */
  sameUser = false;

  private nonce = 'c0';

  /** Names this connection: a new one for every connect, never the same twice in a page. */
  get connection(): string {
    return this.nonce;
  }
  private counter = 0;
  private readonly inflight = new Map<string, Pending>();
  private readonly eventListeners = new Set<(event: EventFrame) => void>();
  private readonly closeListeners = new Set<(reason: string) => void>();
  private readonly malformedListeners = new Set<(reason: string) => void>();
  private readonly writeListeners = new Set<() => void>();
  private readonly lostListeners = new Set<LostListener>();
  private detachers: (() => void)[] = [];

  constructor(private readonly transport: Transport) {}

  /**
   * Open the pipe. A fresh nonce means a response still in flight on the old
   * connection cannot match an id issued on the new one.
   */
  async connect(): Promise<Connected> {
    this.detach();
    // Nothing of the old connection can be answered now, and what waits for it must know.
    this.failInflight('a new connection replaced this one');
    this.nonce = `c${++connectionSeq}`;
    this.counter = 0;
    this.capabilities = null;
    this.sameUser = false;
    const mine = [
      this.transport.onLine((line) => this.handleLine(line)),
      this.transport.onClose((reason) => this.handleClose(reason)),
    ];
    this.detachers = mine;
    try {
      const reached = await this.transport.connect();
      // A later connect says it for itself.
      if (this.detachers === mine) this.sameUser = reached.sameUser;
      return reached;
    } catch (err) {
      // Only this connect's own listeners: a later connect, or a close, has
      // replaced them already when this one fails after it.
      if (this.detachers === mine) this.detach();
      throw toError(err);
    }
  }

  /** Close on our terms: in-flight requests fail, no close event is raised. */
  async close(): Promise<void> {
    this.detach();
    this.failInflight('client closed the connection');
    await this.transport.close();
  }

  /** Register this connection for pushes, those about sync too (D379); the daemon acks, it sends no snapshot. An older one ignores `sync`. */
  async subscribe(): Promise<void> {
    const id = this.nextId();
    const { result } = await this.send<{ subscribed?: boolean }>(id, { method: 'subscribe', id, params: { sync: true } });
    if (result?.subscribed !== true) {
      throw new ApiError('unavailable', 'desktop client: subscribe was not acknowledged');
    }
  }

  async request<T>(method: string, params: Record<string, unknown> = {}): Promise<T> {
    return (await this.ask<T>(method, params)).result;
  }

  /** `request`, for who wants to know the step it wrote. */
  async ask<T>(method: string, params: Record<string, unknown>): Promise<Answer<T>> {
    let sent = false;
    // The connection it goes out on: a write that gets no answer is of the store behind that one.
    const connection = this.nonce;
    try {
      this.gate(method, params);
      const id = this.nextId();
      sent = true;
      return await this.send<T>(id, { tasqx: '1', id, method, params });
    } catch (err) {
      if (err instanceof ApiError) err.asked = said(method, params);
      if (sent && !isRead(method, params) && !SHOWN_AGAIN.test(method)) this.tellLost(toApiError(err), method, params, connection);
      throw err;
    }
  }

  private tellLost(error: ApiError, method: string, params: Record<string, unknown>, connection: string): void {
    if (maybeSaved(error)) for (const listener of [...this.lostListeners]) listener(error, method, params, connection);
  }

  async loadCapabilities(): Promise<Capabilities> {
    const result = await this.request<unknown>('core.capabilities');
    this.capabilities = toCapabilities(result);
    this.urgencyFull = this.capabilities.urgency_full;
    return this.capabilities;
  }

  supports(method: string): boolean {
    return this.capabilities?.methods.includes(method) ?? false;
  }

  supportsParam(method: string, key: string): boolean {
    return this.capabilities?.params[method]?.includes(key) ?? false;
  }

  onEvent(cb: (event: EventFrame) => void): () => void {
    this.eventListeners.add(cb);
    return () => this.eventListeners.delete(cb);
  }

  onClose(cb: (reason: string) => void): () => void {
    this.closeListeners.add(cb);
    return () => this.closeListeners.delete(cb);
  }

  /**
   * A line that is neither a response nor an event. There is only one reader,
   * so the connection controller learns about it here and resyncs.
   */
  onMalformed(cb: (reason: string) => void): () => void {
    this.malformedListeners.add(cb);
    return () => this.malformedListeners.delete(cb);
  }

  /** How many changes are sent and not answered yet. */
  readonly writesOut = (): number => [...this.inflight.values()].filter(({ write }) => write).length;

  readonly onWrites = (cb: () => void): (() => void) => {
    this.writeListeners.add(cb);
    return () => this.writeListeners.delete(cb);
  };

  /** Every change passes here, so one that may be saved without an answer is known whatever made it (D336). */
  readonly onLost = (cb: LostListener): (() => void) => {
    this.lostListeners.add(cb);
    return () => this.lostListeners.delete(cb);
  };

  private nextId(): string {
    return `${this.nonce}-${++this.counter}`;
  }

  /** The one writer. The pending entry exists before the line leaves. */
  private send<T>(id: string, frame: Record<string, unknown>): Promise<Answer<T>> {
    const method = String(frame['method']);
    const reads = isRead(method, frame['params']);
    const limit = LONG.has(method) ? REPORT_DEADLINE_MS : REPLY_DEADLINE_MS;
    const pending = new Promise<Answer<T>>((resolve, reject) => {
      const deadline = setTimeout(() => {
        this.take(id)?.reject(new ApiError('internal', unanswered(reads, limit), { unanswered: !reads }));
      }, limit);
      this.inflight.set(id, { write: !reads, resolve: (answer) => resolve(answer as Answer<T>), reject, deadline });
    });
    for (const listener of [...this.writeListeners]) listener();
    // A line the transport could not hand over may still have reached the daemon.
    this.transport.send(JSON.stringify(frame)).catch((err: unknown) => {
      this.take(id)?.reject(err instanceof ApiError ? err : new ApiError('transport_unavailable', `transport unavailable: ${toError(err).message}`));
    });
    return pending;
  }

  /** The request `id`, no longer waiting: whoever takes it settles it. */
  private take(id: string): Pending | undefined {
    const pending = this.inflight.get(id);
    clearTimeout(pending?.deadline);
    this.inflight.delete(id);
    for (const listener of [...this.writeListeners]) listener();
    return pending;
  }

  /** Refuse client-side a change while the view is not live, and what the daemon told us it does not have. */
  private gate(method: string, params: Record<string, unknown>): void {
    if (this.paused && !isRead(method, params)) throw new ApiError('unavailable', 'Changes are paused until the daemon answers; nothing was sent.');
    if (this.capabilities === null) {
      if (method === 'core.capabilities') return;
      throw new ApiError(
        'bad_request',
        `desktop client: method "${method}" was called before core.capabilities was loaded`,
      );
    }
    if (!this.supports(method)) {
      throw new ApiError(
        'bad_request',
        `desktop client: method "${method}" is not in core.capabilities`,
      );
    }
    for (const key of Object.keys(params)) {
      if (!this.supportsParam(method, key)) {
        throw new ApiError(
          'bad_request',
          `desktop client: param "${key}" is not in core.capabilities for method "${method}"`,
        );
      }
    }
  }

  /** The one reader. */
  private handleLine(line: string): void {
    const frame = parseFrame(line);
    if (frame.kind === 'malformed') {
      for (const listener of [...this.malformedListeners]) listener(frame.reason);
      return;
    }
    if (frame.kind === 'event') {
      for (const listener of [...this.eventListeners]) listener(frame.event);
      return;
    }
    const pending = this.take(frame.response.id);
    if (!pending) {
      this.droppedResponses += 1;
      return;
    }
    if (frame.response.ok) pending.resolve(frame.response);
    else pending.reject(ApiError.fromBody(frame.response.error));
  }

  private handleClose(reason: string): void {
    this.failInflight(reason);
    for (const listener of [...this.closeListeners]) listener(reason);
  }

  private failInflight(reason: string): void {
    const code: ErrorCode = 'transport_unavailable';
    for (const id of [...this.inflight.keys()]) this.take(id)?.reject(new ApiError(code, `transport unavailable: ${reason}`));
  }

  private detach(): void {
    for (const off of this.detachers) off();
    this.detachers = [];
  }
}
