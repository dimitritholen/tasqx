import type { ApiClient } from '../api/client';
import { ApiError, maybeSaved, toApiError } from '../api/envelope';
import type { Answer } from '../api/envelope';
import { redoneText, refusedText, undoneText, wroteText } from './stepWords';
import type { Press, Redone, Undone } from './stepWords';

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

/** How far back `recheck` looks for a step; the daemon tries to undo each one it lists. */
const LOOK_BACK = 20;

const TOO_OLD = 'The tasqx daemon is older than this app and does not number its steps, so nothing can be undone or redone here. Update tasqx and restart its daemon.';
const HELD = 'Tasks are still being selected, so nothing was changed. Try again when they are.';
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
  /** How many of those are not sent yet. */
  private unsent = 0;
  private readonly writes = new Set<Promise<void>>();
  private readonly listeners = new Set<() => void>();

  /** `isHeld`: whether no task may be changed now, whoever asks. */
  constructor(
    private readonly client: () => ApiClient,
    private readonly isHeld = () => false,
  ) {}

  readonly get = (): StepSaid | null => this.said;

  /** How many presses wait for their turn: closed now, the window would lose them. */
  readonly waiting = (): number => this.unsent;

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  };

  forget(): void {
    this.store += 1;
    this.drop();
    this.dismiss();
  }

  readonly dismiss = (): void => this.put(null);

  /**
   * Send a change in its turn: an undo pressed while it is out is meant for it
   * and waits, and it waits for an undo that was pressed before it. Else that
   * undo, which names no step, could take this one.
   */
  hold<T>(write: () => Promise<T>): Promise<T> {
    if (this.isHeld()) return Promise.reject(new ApiError('unavailable', HELD));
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

  /** Send one change in its turn, unless `still` throws by then, and say what it did to the task with this `title`. */
  send<T>(method: string, params: Record<string, unknown>, title?: string, still?: () => void): Promise<T> {
    return this.hold(async () => {
      still?.();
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

  /** Say why something that was pressed did nothing. */
  refuse(text: string): void {
    this.say(refusal(text));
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
    const list = async () => this.client().request<{ steps: { step: number; state: string }[] }>('event.steps', { limit: LOOK_BACK });
    const { steps } = await list().catch(() => ({ steps: [] }));
    const isBack = steps.some(({ step, state }) => step === said.step && state === 'undone');
    if (isBack && this.said === said) this.put({ ...said, step: null });
  }

  /** One at a time, in the order they were asked for. */
  private press(what: Press, ask: (client: ApiClient) => Promise<Words>): Promise<void> {
    if (this.isHeld()) {
      this.refuse(HELD);
      return Promise.resolve();
    }
    const { era, store } = this;
    this.pressing += 1;
    this.wait(this.unsent + 1);
    this.last = Promise.all([this.last, ...this.writes])
      .then(async () => {
        if (era !== this.era) return;
        this.wait(this.unsent - 1);
        const words = await this.answer(what, ask, store);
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
    if (maybeSaved(error) && store === this.store) this.drop();
  }

  private drop(): void {
    this.era += 1;
    this.wait(0);
  }

  private wait(unsent: number): void {
    this.unsent = unsent;
    this.tell();
  }

  /** What to say of a press that did nothing. */
  private refused(error: ApiError, press: Press): Words | null {
    if (error.code === 'not_found' && press.step === undefined) {
      const text = `Nothing left to ${press.does === 'undone' ? 'undo' : 'redo'}.`;
      return this.said?.text === text ? null : { text, step: null, refused: false };
    }
    return refusal(error.code === 'conflict' || error.code === 'not_found' ? refusedText(error, press) : error.message);
  }

  private say(words: Words): void {
    this.put({ ...words, seq: ++this.seq });
  }

  private put(said: StepSaid | null): void {
    if (said === this.said) return;
    this.said = said;
    this.tell();
  }

  private tell(): void {
    for (const listener of [...this.listeners]) listener();
  }
}
