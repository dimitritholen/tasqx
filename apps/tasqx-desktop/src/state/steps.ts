import type { ApiClient } from '../api/client';
import { maybeSaved, toApiError } from '../api/envelope';
import type { ApiError } from '../api/envelope';
import type { EventRow, TaskDetail } from '../api/types';
import { redoneText, refusedText, sentence, undoneText } from './stepWords';
import type { Named, Press, Redone, StepList, Undone } from './stepWords';

/**
 * Undo and redo, step by step, and what is said of the last change (D395). The
 * daemon numbers what each call wrote (D390); only it knows what goes back.
 */

export interface StepSaid {
  seq: number;
  text: string;
  /** The step an Undo beside the text takes back; null where there is none, or where it does not go back. */
  step: number | null;
  refused: boolean;
}

type Words = Omit<StepSaid, 'seq'>;

/** Changes that `undo` never takes back are not here: the pane asks about those first, or says them itself. */
const SAID = new Set(
  ['add', 'done', 'cancel', 'reopen', 'start', 'stop', 'modify'].map((op) => `task.${op}`).concat('tag.add', 'tag.remove', 'annotation.add', 'annotation.update', 'dependency.remove'),
);

/** How far back the step of a write that just landed can be: other sessions write too. */
const RECENT = 5;
/** How far back the two steps of a refusal are looked for; each is tried by the daemon. */
const LOOK_BACK = 20;

const TOO_OLD = 'The tasqx daemon is older than this app and does not number its steps, so nothing can be undone or redone here. Update tasqx and restart its daemon.';

const hasSteps = (client: ApiClient): boolean => client.supports('event.redo') && client.supportsParam('event.revert', 'step');

const refusal = (text: string): Words => ({ text, step: null, refused: true });

export class Steps {
  private said: StepSaid | null = null;
  private seq = 0;
  /** Bumped when another store opens: an answer about the one before is not said. */
  private store = 0;
  /** Bumped with it, and when a press got no answer: what was pressed before that is not sent. */
  private era = 0;
  private last: Promise<void> = Promise.resolve();
  /** When the newest press may go into the queue. */
  private ready: Promise<unknown> = Promise.resolve();
  private readonly writes = new Set<Promise<unknown>>();
  private readonly listeners = new Set<() => void>();

  constructor(
    private readonly client: () => ApiClient,
    /** Read a task again; it throws what the daemon said. */
    private readonly read: (id: string) => Promise<TaskDetail>,
  ) {}

  readonly get = (): StepSaid | null => this.said;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  forget(): void {
    this.store += 1;
    this.era += 1;
    this.dismiss();
  }

  readonly dismiss = (): void => this.put(null);

  /** An undo pressed while `write` is out is meant for it, so it waits. */
  hold<T>(write: Promise<T>): Promise<T> {
    const settled: Promise<unknown> = write.then(
      () => this.writes.delete(settled),
      () => this.writes.delete(settled),
    );
    this.writes.add(settled);
    return write;
  }

  /** Take back `step`, or else the newest one that is left. */
  undo(step?: number): Promise<void> {
    if (this.said !== null && this.said.step === step) this.put({ ...this.said, step: null });
    return this.press({ step, does: 'undone' }, async (client) => {
      const answer = await client.request<Undone>('event.revert', step === undefined ? {} : { step });
      return { text: undoneText(answer), step: null, refused: false };
    });
  }

  redo(): Promise<void> {
    return this.press({ does: 'redone' }, async (client) => {
      const answer = await client.request<Redone>('event.redo', {});
      return { text: redoneText(answer), step: answer.step, refused: false };
    });
  }

  /** Say what a write did to `task`, which was at `rev` before it. It is saved already, so nobody waits for this. */
  wrote(method: string, task: Named, rev: number | undefined): Promise<void> {
    if (!SAID.has(method)) return Promise.resolve();
    const op = method.replace('task.', '');
    return this.queue(async () => {
      try {
        const client = this.client();
        return hasSteps(client) ? await this.madeBy(client, op, task.id, rev) : { text: sentence(op, null, task), step: null, refused: false };
      } catch (err) {
        return { text: `${sentence(op, null, task)}. Undo is not offered here: ${toApiError(err).message}`, step: null, refused: false };
      }
    });
  }

  /**
   * No write answers with its step. Each raises the revision by one, so when it
   * is one higher after the steps were read, the newest one here is ours.
   */
  private async madeBy(client: ApiClient, op: string, id: string, rev: number | undefined): Promise<Words | null> {
    const { steps } = await client.request<StepList>('event.steps', { limit: RECENT });
    const now = await this.read(id);
    if (now._rev === rev) return null;
    const isIt = (event: EventRow) => event.entity_id === id && event.op === op;
    const made = rev !== undefined && now._rev === rev + 1 ? steps.find(({ events }) => events.some(isIt)) : undefined;
    return { text: sentence(op, made?.events.find(isIt)?.payload ?? null, now), step: made?.state === 'undoable' ? made.step : null, refused: false };
  }

  private async press(what: Press, ask: (client: ApiClient) => Promise<Words>): Promise<void> {
    const { era } = this;
    this.ready = Promise.all([this.ready, ...this.writes]);
    await this.ready;
    return this.queue(async () => {
      try {
        const client = this.client();
        return hasSteps(client) ? await ask(client) : refusal(TOO_OLD);
      } catch (err) {
        return this.refused(toApiError(err), what);
      }
    }, era);
  }

  /** What to say of a press that did nothing. The words of the core name steps and commands of a terminal. */
  private async refused(error: ApiError, press: Press): Promise<Words | null> {
    // Whoever pressed on could not know whether this one went.
    if (maybeSaved(error)) this.era += 1;
    if (error.code === 'not_found' && press.step === undefined) {
      const text = `Nothing left to ${press.does === 'undone' ? 'undo' : 'redo'}.`;
      return this.said?.text === text ? null : { text, step: null, refused: false };
    }
    if (error.code !== 'conflict' && error.code !== 'not_found') return refusal(error.message);
    const inTheWay = error.data?.['data'] as { step?: number | null } | undefined;
    // Without the list there is still a refusal to tell.
    const list = await this.client().request<StepList>('event.steps', { limit: LOOK_BACK }).catch(() => ({ next: null, steps: [] }));
    return refusal(refusedText(list, inTheWay?.step, press));
  }

  /** One at a time, in the order they were asked for. */
  private queue(work: () => Promise<Words | null>, era = this.era): Promise<void> {
    const { store } = this;
    this.last = this.last.then(async () => {
      if (era !== this.era) return;
      const words = await work();
      if (words !== null && store === this.store) this.put({ ...words, seq: ++this.seq });
    });
    return this.last;
  }

  private put(said: StepSaid | null): void {
    if (said === this.said) return;
    this.said = said;
    for (const listener of [...this.listeners]) listener();
  }
}
