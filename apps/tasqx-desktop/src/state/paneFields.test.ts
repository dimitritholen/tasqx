import { ApiClient } from '../api/client';
import type { TaskDetail } from '../api/types';
import { EDIT_CAPABILITIES, fails, ScriptedTransport, taskDetail } from '../test/scripted';
import { isStale } from './edit';
import { movedOn } from './paneFields';
import { DashboardStore } from './store';

/**
 * Any order of typing, saving, discarding, switching, somebody else's writes,
 * and requests and answers that are late and overtake each other (D329). The
 * reader's side of it is one rule: typed text goes when its own save succeeded
 * and nothing was typed since, or when they discard it, and never otherwise.
 * Meanwhile a question is answered yes and closed, and its answer can get
 * lost: that is known of the task until a later one is answered or the reader
 * has checked, and touches no text.
 * A failure names the seed that replays it.
 */

const RUNS = 250;
const STEPS = 60;
const TASKS = [1, 2];
const TEXTS = ['a', 'b', 'c'];
const uuid = (id: number) => `uuid-${id}`;
const flush = () => new Promise((resolve) => setImmediate(resolve));

/** mulberry32: the same steps for the same seed. */
function random(seed: number): (below: number) => number {
  let state = seed;
  return (below) => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) % below;
  };
}

/** One text a task holds, as the daemon keeps it: compared by revision where it is written. */
class Daemon {
  /** Every text a revision ever had, by task. */
  readonly past = new Map(TASKS.map((id) => [uuid(id), ['', `${uuid(id)}a`]]));
  /** The revisions somebody else made, by task. */
  readonly foreign = new Map(TASKS.map((id) => [uuid(id), new Set<number>()]));
  readonly saved = new Map<string, boolean>();
  /** What of somebody else's the last save of a task was written over. */
  readonly replaced = new Map<string, string | undefined>();
  readonly wrong: string[] = [];
  private readonly writing = new Set<string>();
  private removals = 0;
  /** Requests it has not seen yet, and answers the pane has not. */
  readonly requests: (() => void)[] = [];
  readonly answers: (() => void)[] = [];

  read(id: string): TaskDetail {
    const past = this.past.get(id)!;
    const text = past.at(-1)!;
    const note = { id: 'n', body: text, created: '' };
    return taskDetail({ short_id: Number(id.slice(5)), title: text, annotations: [note], annotations_total: 1, _rev: past.length - 1 });
  }

  write(id: string, text: string, rev?: unknown): unknown {
    const past = this.past.get(id)!;
    if (rev !== undefined && rev !== past.length - 1) return fails('conflict', 'it moved on');
    past.push(text);
    return { _rev: past.length - 1, set: { title: text } };
  }

  /** Seen by the daemon at one time and answered at another. */
  private late(answer: () => unknown): Promise<unknown> {
    return new Promise((resolve) =>
      this.requests.push(() => {
        const value = answer();
        this.answers.push(() => resolve(value));
      }),
    );
  }

  somebody(id: string, text: string): void {
    this.write(id, text);
    this.foreign.get(id)!.add(this.past.get(id)!.length - 1);
  }

  private async save(id: string, text: string, rev: unknown): Promise<unknown> {
    if (this.writing.has(id)) this.wrong.push(`two writes of ${id} are out`);
    if (!text.startsWith(id)) this.wrong.push(`${text} was sent to ${id}`);
    this.writing.add(id);
    const answer = await this.late(() => {
      const [past, at] = [this.past.get(id)!, this.past.get(id)!.length - 1];
      this.replaced.set(id, this.foreign.get(id)!.has(at) ? past[at] : undefined);
      return this.write(id, text, rev);
    });
    this.writing.delete(id);
    this.saved.set(id, (answer as { _rev?: number })._rev !== undefined);
    return answer;
  }

  /** An annotation taken away; every other answer to that never arrives. */
  private remove(): Promise<unknown> {
    return this.late(() => (this.removals++ % 2 === 0 ? fails('transport_unavailable', 'no answer') : { short_id: 1 }));
  }

  async connect(): Promise<DashboardStore> {
    type Params = Record<string, unknown>;
    const transport = new ScriptedTransport({
      'core.capabilities': EDIT_CAPABILITIES,
      'task.get': ({ ref }: Params) => this.late(() => this.read(typeof ref === 'number' ? uuid(ref) : String(ref))),
      'task.modify': ({ ref, set, expected_rev }: Params) => this.save(String(ref), (set as { title: string }).title, expected_rev),
      'annotation.remove': () => this.remove(),
      'annotation.update': ({ ref, body, expected_rev }: Params) => this.save(String(ref), String(body), expected_rev),
    });
    const client = new ApiClient(transport);
    await client.connect();
    await client.loadCapabilities();
    const store = new DashboardStore();
    store.attach(client);
    return store;
  }
}

/** One way to edit: the task form or an annotation. */
interface Editor {
  type: (task: TaskDetail, text: string) => void;
  save: (task: TaskDetail) => Promise<unknown>;
  discard: (id: string) => void;
  /** What is typed for the task; null when nothing is. */
  text: (id: string) => string | null;
  /** What it shows as the text the reader started from. */
  base: (id: string) => string | undefined;
  /** Whether it says that somebody else wrote. */
  warns: (task: TaskDetail) => boolean;
}

function form(store: DashboardStore): Editor {
  const draft = (id: string) => store.getState().drafts[id];
  const warns = (task: TaskDetail) => draft(task.id) !== undefined && (draft(task.id)!.conflict || isStale(draft(task.id)!, task));
  return {
    type: (task, text) => {
      store.edits.open(task);
      store.edits.setValue(task.id, 'title', text);
    },
    // Told that it changed, the reader writes over what they were shown.
    save: (task) => store.edits.save(task.id, warns(task) ? task._rev : undefined),
    discard: (id) => store.edits.discard(id),
    text: (id) => (draft(id)?.edits.title === undefined ? null : draft(id)!.values.title),
    base: (id) => draft(id)?.base.title,
    warns,
  };
}

function annotation(store: DashboardStore): Editor {
  const kind = 'edit-note:n';
  const typed = (id: string) => store.getState().paneText[`${id}:${kind}`];
  const body = (task: TaskDetail) => task.annotations[0]!.body;
  return {
    type: (task, text) => {
      const { base = body(task), saved } = typed(task.id) ?? {};
      store.fields.setText(task.id, kind, { task: { id: task.id, shortId: task.short_id, title: '' }, kind, text, base, saved });
    },
    save: ({ id, ...task }) => {
      const guard = { id, rev: task._rev, same: () => false };
      return store.fields.submitOnce(id, kind, async () => {
        await store.task.write(id, 'annotation.update', { ref: id, annotation_id: 'n', body: typed(id)!.text }, guard);
        return body(store.task.newest(id)!);
      });
    },
    discard: (id) => store.fields.discard(id, kind),
    text: (id) => typed(id)?.text ?? null,
    base: (id) => typed(id)?.base,
    warns: (task) => typed(task.id) !== undefined && movedOn(typed(task.id)!, body(task)),
  };
}

/** The reader: what they typed, and which of it their save took along. */
class Reader {
  private open = 1;
  private typed = 0;
  readonly mine = new Map<string, { text: string; edit: number }>();
  readonly out = new Set<string>();

  constructor(
    private readonly store: DashboardStore,
    private readonly daemon: Daemon,
    private readonly editor: Editor,
  ) {}

  private task(): TaskDetail | undefined {
    return this.store.task.newest(uuid(this.open));
  }

  /** Every text names its task, so that one sent to another shows. */
  type(letter: string): void {
    const task = this.task();
    if (task === undefined) return;
    const text = task.id + letter;
    this.editor.type(task, text);
    this.mine.set(task.id, { text, edit: ++this.typed });
  }

  save(): void {
    const task = this.task();
    const sent = task && this.mine.get(task.id);
    if (task === undefined || sent === undefined) return;
    const first = !this.out.has(task.id);
    const known = this.editor.warns(task) ? undefined : this.editor.base(task.id);
    this.out.add(task.id);
    void this.editor.save(task).then(() => first && this.answered(task.id, sent.edit, known));
  }

  private answered(id: string, edit: number, known: string | undefined): void {
    this.out.delete(id);
    if (this.daemon.saved.get(id) !== true) return;
    if (this.mine.get(id)?.edit === edit) this.mine.delete(id);
    const over = this.daemon.replaced.get(id);
    if (known !== undefined && over !== undefined && over !== known) this.daemon.wrong.push(`${over} was written over unseen`);
  }

  discard(): void {
    this.editor.discard(uuid(this.open));
    this.mine.delete(uuid(this.open));
  }

  show(id: number): void {
    this.open = id;
    this.store.setRoute({ ...this.store.getRoute(), sel: id });
    void this.store.task.loadByNumber(id);
  }
}

/** A question of the pane, which can be closed while what it sent is out. */
class Prompt {
  private readonly field = 'ask-note:n';
  readonly unanswered = new Set<string>();

  constructor(private readonly store: DashboardStore) {}

  yes(id: string): void {
    if (this.store.getState().paneWrites[`${id}:${this.field}`]?.busy === true) return;
    const send = async () => void (await this.store.task.write(id, 'annotation.remove', { ref: id, annotation_id: 'n' }));
    void this.store.fields.submitOnce(id, this.field, send).then((done) => {
      if (done) this.unanswered.delete(id);
      else this.unanswered.add(id);
    });
  }

  /** What leaving a question does to its write. */
  close(id: string): void {
    this.store.fields.settle(id, this.field);
  }

  checked(id: string): void {
    this.store.fields.checked(id);
    this.unanswered.delete(id);
  }

  check(): void {
    expect(new Set(Object.keys(this.store.getState().unanswered)), 'tasks with an unanswered write').toEqual(this.unanswered);
  }
}

function check(store: DashboardStore, daemon: Daemon, reader: Reader, editor: Editor): void {
  expect(daemon.wrong).toEqual([]);
  for (const id of TASKS.map(uuid)) {
    expect(editor.text(id), `typed for ${id}`).toBe(reader.mine.get(id)?.text ?? null);
    const read = store.task.newest(id);
    if (read === undefined || reader.out.has(id)) continue;
    if (daemon.foreign.get(id)!.size === 0) expect(editor.warns(read), `${id}: nobody else wrote`).toBe(false);
    const draft = store.getState().drafts[id];
    if (draft !== undefined) expect(draft.base.title, `the base of ${id}`).toBe(daemon.past.get(id)![draft.baseRev]);
  }
}

async function play(seed: number, edits: (store: DashboardStore) => Editor): Promise<void> {
  const pick = random(seed);
  const daemon = new Daemon();
  const store = await daemon.connect();
  const editor = edits(store);
  const reader = new Reader(store, daemon, editor);
  const prompt = new Prompt(store);
  const next = (queue: (() => void)[]) => queue.splice(pick(queue.length || 1), 1)[0]?.();
  const type = () => reader.type(TEXTS[pick(3)]!);
  const see = () => next(daemon.requests);
  const hear = () => next(daemon.answers);
  const other = () => uuid(TASKS[pick(2)]!);
  const somebody = (id = other()) => daemon.somebody(id, id + TEXTS[pick(3)]!);
  const steps = { type, again: type, save: () => reader.save(), discard: () => reader.discard(), see, saw: see, hear, heard: hear };
  const rare = { somebody: () => somebody(), push: () => void store.task.refresh(), show: () => reader.show(TASKS[pick(2)]!) };
  const ask = { yes: () => prompt.yes(other()), close: () => prompt.close(other()), checked: () => prompt.checked(other()) };
  const all = Object.entries({ ...steps, ...rare, ...ask });
  reader.show(1);
  for (let step = 0; step < STEPS; step++) {
    const [name, run] = all[pick(all.length)]!;
    run();
    await flush();
    try {
      check(store, daemon, reader, editor);
      prompt.check();
    } catch (err) {
      throw new Error(`seed ${seed}, step ${step}, ${name}: ${(err as Error).message}`, { cause: err });
    }
  }
}

it.each([
  ['the task form', form],
  ['an annotation', annotation],
])('%s keeps what was typed until its own save or a discard', async (_what, edits) => {
  for (let seed = 1; seed <= RUNS; seed++) await play(seed, edits);
});
