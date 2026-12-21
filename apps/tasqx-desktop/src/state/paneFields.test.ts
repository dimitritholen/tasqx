import { ApiClient } from '../api/client';
import { EDIT_CAPABILITIES, fails, ScriptedTransport, taskDetail } from '../test/scripted';
import { DashboardStore } from './store';

/**
 * Any order of typing, sending, answers, switching and removal (D329): what
 * was typed after a submit is never lost, and no write goes to another item
 * than the one it was typed for. A failure names the seed that replays it.
 */

const TASKS = [1, 2, 3];
const RUNS = 150;
const STEPS = 40;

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

const flush = () => new Promise((resolve) => setImmediate(resolve));

/** What the reader should find in one task's field; null: nothing of theirs. */
interface Expected {
  mine: string | null;
  /** The text of the write that is out. */
  out: string | null;
  /** Typed or cleared since that write went out. */
  since: boolean;
}

async function play(seed: number, edits: boolean): Promise<void> {
  const pick = random(seed);
  const kind = edits ? 'edit-note:n' : 'note';
  const method = edits ? 'annotation.update' : 'annotation.add';
  const gone = new Set<number>();
  const body = new Map(TASKS.map((id) => [id, `${id}:a`]));
  const waiting: { id: number; text: string; answer: (value: unknown) => void }[] = [];
  const transport = new ScriptedTransport({
    'core.capabilities': EDIT_CAPABILITIES,
    'task.get': ({ ref }: Record<string, unknown>) => {
      const id = Number(String(ref).replace('uuid-', ''));
      return gone.has(id) ? fails('not_found', `no task ${id}`) : taskDetail({ short_id: id });
    },
    [method]: ({ ref, body: text }: Record<string, unknown>) =>
      new Promise((answer) => waiting.push({ id: Number(String(ref).replace('uuid-', '')), text: String(text), answer })),
  });
  const client = new ApiClient(transport);
  await client.connect();
  await client.loadCapabilities();
  const store = new DashboardStore();
  store.attach(client);
  const model = new Map(TASKS.map((id): [number, Expected] => [id, { mine: null, out: null, since: false }]));
  let open = 1;
  const typed = (id: number) => store.getState().paneText[`uuid-${id}:${kind}`];

  function type(text: string): void {
    const base = typed(open)?.base ?? (edits ? body.get(open) : undefined);
    const task = { id: `uuid-${open}`, shortId: open, title: '' };
    store.fields.setText(task.id, kind, { task, kind, text, base });
    Object.assign(model.get(open)!, { mine: text, since: true });
  }
  function clear(): void {
    store.fields.setText(`uuid-${open}`, kind, null);
    Object.assign(model.get(open)!, { mine: null, since: true });
  }
  function submit(): void {
    const [id, text, now] = [`uuid-${open}`, typed(open)?.text, model.get(open)!];
    if (text === undefined) return;
    void store.fields.submitOnce(id, kind, async () => void (await store.task.write(id, method, { ref: id, body: text })));
    if (now.out === null) Object.assign(now, { out: text, since: false });
  }
  function answer(ok: boolean): void {
    const [write] = waiting.splice(pick(waiting.length || 1), 1);
    if (write === undefined) return;
    const now = model.get(write.id)!;
    const lands = ok && !gone.has(write.id);
    if (lands) body.set(write.id, write.text);
    if (lands && !now.since) now.mine = null;
    now.out = null;
    write.answer(lands ? {} : fails('conflict', 'refused'));
  }
  const steps = [
    () => type(`${open}:${'abc'[pick(3)]!}`),
    () => type(`${open}:${'abc'[pick(3)]!}`),
    clear,
    submit,
    submit,
    () => answer(true),
    () => answer(false),
    () => void store.task.loadByNumber((open = TASKS[pick(3)]!)),
    () => void gone.add(TASKS[pick(12)] ?? 0),
  ];

  for (let step = 0; step < STEPS; step++) {
    steps[pick(steps.length)]!();
    await flush();
    for (const { id, text } of waiting) expect(text, `seed ${seed}: sent to #${id}`).toMatch(new RegExp(`^${id}:`));
    for (const [id, { mine, out }] of model) {
      const found = typed(id)?.text ?? null;
      // An edit back at what the annotation says is none, once no write is out.
      const none = edits && out === null && found === null && mine === body.get(id);
      if (!none) expect(found, `seed ${seed}, step ${step}: #${id}`).toBe(mine);
    }
  }
}

it.each([
  ['a field that adds', false],
  ['a field that edits', true],
])('%s loses nothing typed after a submit, and sends it nowhere else', async (_what, edits) => {
  for (let seed = 1; seed <= RUNS; seed++) await play(seed, edits);
});
