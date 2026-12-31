import type { ApiClient } from '../api/client';
import { ApiError, maybeSaved, toApiError } from '../api/envelope';
import type { Answer } from '../api/envelope';
import { redoneText, refusedText, undoneText, wroteText } from './stepWords';
import type { Press, Redone, StepList, Undone } from './stepWords';

/**
 * Undo and redo, step by step, and what is said of the last change (D395). The
 * daemon answers a write with the number of what it wrote (D396); only it knows
 * what goes back.
 */

export interface StepSaid {
  seq: number;
  text: string;
  /** The step an Undo beside the text takes back; null where it never goes back. */
  step: number | null;
  refused: boolean;
}

type Words = Omit<StepSaid, 'seq'>;

/** How far back a step is looked for; the daemon tries to undo each one it lists. */
const LOOK_BACK = 20;

const TOO_OLD = 'The tasqx daemon is older than this app and does not number its steps, so nothing can be undone or redone here. Update tasqx and restart its daemon.';
const AWAY = 'The app is not connected to the daemon now. Nothing was sent; undo and redo work again when it is.';

const hasSteps = (client: ApiClient): boolean => client.supports('event.redo') && client.supportsParam('event.revert', 'step');

const refusal = (text: string): Words => ({ text, step: null, refused: true });

/** Two changes that `undo` always refuses: a reopen, and a start that ended the claim of another (D391, D392). */
const neverGoesBack = (method: string, params: Record<string, unknown>): boolean => method === 'task.reopen' || (method === 'task.start' && params['force_claim'] === true);

export class Steps {
  private said: StepSaid | null = null;
  private seq = 0;
  /** Bumped when another store opens: an answer about the one before is not said. */
  private store = 0;
  /** Bumped with it, and when a change got no answer: what was pressed before that is not sent. */
  private era = 0;
  /** The newest press, done when it is answered; how many are not. */
  private last: Promise<void> = Promise.resolve();
  private pressing = 0;
  private readonly writes = new Set<Promise<void>>();
  private readonly listeners = new Set<() => void>();

  constructor(private readonly client: () => ApiClient) {}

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

  /**
   * Send a change in its turn: an undo pressed while it is out is meant for it
   * and waits, and it waits for an undo that was pressed before it. Else that
   * undo, which names no step, could take this one.
   */
  hold<T>(write: () => Promise<T>): Promise<T> {
    const { store } = this;
    const inTurn = (): Promise<T> => {
      if (store !== this.store) throw new ApiError('unavailable', 'Another task file is open by now, so nothing was sent.');
      return write();
    };
    const sent = this.pressing === 0 ? write() : this.last.then(inTurn);
    const settled: Promise<void> = sent.then(
      () => void this.writes.delete(settled),
      (err: unknown) => {
        this.writes.delete(settled);
        this.lost(toApiError(err), store);
      },
    );
    this.writes.add(settled);
    return sent;
  }

  /** Send one change to a task, which has this `title`, and say what it did. */
  send<T>(method: string, params: Record<string, unknown>, title?: string): Promise<T> {
    return this.hold(async () => {
      const answer = await this.client().ask<T>(method, params);
      this.wrote(method, params, answer, title);
      return answer.result;
    });
  }

  /** Say what a write did. Without a step it changed nothing, or the daemon is too old to undo it. */
  wrote(method: string, params: Record<string, unknown>, { result, step }: Answer<unknown>, title?: string): void {
    const text = step === null ? null : wroteText(method, params, result, title);
    if (text !== null) this.say({ text, step: neverGoesBack(method, params) ? null : step, refused: false });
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

  /** Something was undone, maybe elsewhere: what the line offers to undo may be back already. */
  async recheck(): Promise<void> {
    const { said } = this;
    if (said === null || said.step === null || this.pressing > 0) return;
    const { steps } = await this.list();
    const isBack = steps.some(({ step, state }) => step === said.step && state === 'undone');
    if (isBack && this.said === said) this.put({ ...said, step: null });
  }

  /** One at a time, in the order they were asked for. */
  private press(what: Press, ask: (client: ApiClient) => Promise<Words>): Promise<void> {
    const { era, store } = this;
    this.pressing += 1;
    this.last = Promise.all([this.last, ...this.writes])
      .then(async () => {
        const words = era === this.era ? await this.answer(what, ask, store) : null;
        if (words !== null && store === this.store) this.say(words);
      })
      .finally(() => void (this.pressing -= 1));
    return this.last;
  }

  private async answer(what: Press, ask: (client: ApiClient) => Promise<Words>, store: number): Promise<Words | null> {
    try {
      const client = this.client();
      if (client.paused || client.capabilities === null) return refusal(AWAY);
      return hasSteps(client) ? await ask(client) : refusal(TOO_OLD);
    } catch (err) {
      const error = toApiError(err);
      this.lost(error, store);
      return this.refused(error, what);
    }
  }

  /** Whoever pressed on after a change that got no answer could not know whether it went. */
  private lost(error: ApiError, store: number): void {
    if (maybeSaved(error) && store === this.store) this.era += 1;
  }

  /** What to say of a press that did nothing. The words of the core name steps and commands of a terminal. */
  private async refused(error: ApiError, press: Press): Promise<Words | null> {
    if (error.code === 'not_found' && press.step === undefined) {
      const text = `Nothing left to ${press.does === 'undone' ? 'undo' : 'redo'}.`;
      return this.said?.text === text ? null : { text, step: null, refused: false };
    }
    if (error.code !== 'conflict' && error.code !== 'not_found') return refusal(error.message);
    const inTheWay = error.data?.['data'] as { step?: number | null } | undefined;
    return refusal(refusedText(await this.list(), inTheWay?.step, press));
  }

  /** The newest steps. It only adds to what is said: the daemon refuses what cannot be undone, with or without it. */
  private async list(): Promise<StepList> {
    try {
      return await this.client().request<StepList>('event.steps', { limit: LOOK_BACK });
    } catch {
      return { next: null, steps: [] };
    }
  }

  private say(words: Words): void {
    this.put({ ...words, seq: ++this.seq });
  }

  private put(said: StepSaid | null): void {
    if (said === this.said) return;
    this.said = said;
    for (const listener of [...this.listeners]) listener();
  }
}
