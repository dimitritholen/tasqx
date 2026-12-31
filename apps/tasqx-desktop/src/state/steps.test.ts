import { expect, it, vi } from 'vitest';

import type { ApiClient } from '../api/client';
import { ApiError } from '../api/envelope';
import { Steps } from './steps';

/** The class on a client that answers from a table; the screens' tests have the real one. */

const ID = 'task-7';
const event = (op: string, payload: unknown = {}, id = ID) => ({ id: 'e', entity: 'task', entity_id: id, op, payload, ts: '', actor: 'user' });
const change = (n: number, restored: Record<string, unknown> = {}, op = 'done') => ({ short_id: n, title: `Task ${n}`, reverted: { op }, restored });
const undone = (...ids: number[]) => ({ step: 4, changes: ids.map((n) => change(n)) });

type Answers = Record<string, (params: Record<string, unknown>) => unknown>;

function steps(answers: Answers, over: Partial<Record<'paused' | 'capabilities' | 'supports' | 'supportsParam', unknown>> = {}) {
  const calls: [string, unknown][] = [];
  const request = async (method: string, params: Record<string, unknown> = {}) => {
    calls.push([method, params]);
    return answers[method]!(params);
  };
  // Each write is the step after the one before.
  let step = 7;
  const ask = async (method: string, params: Record<string, unknown>) => ({ result: await request(method, params), step: ++step });
  const client = { paused: false, capabilities: {}, supportsParam: () => true, supports: () => true, request, ask, ...over } as unknown as ApiClient;
  return { calls, methods: () => calls.map(([method]) => method), it: new Steps(() => client) };
}
const throws = (error: ApiError) => () => {
  throw error;
};
const lost = throws(new ApiError('internal', 'no answer in 30 s', { unanswered: true }));
/** An answer that comes when the test says so. */
function later<T>(value: T) {
  let come = (): void => undefined;
  const answer = new Promise<T>((resolve) => (come = () => resolve(value)));
  return { answer: () => answer, come: () => come() };
}
const settle = () => new Promise((done) => setTimeout(done));

const seven = { short_id: 7 };
it.each([
  ['task.modify', { set: { due: 'x' } }, seven, 'Changed #7 “Fix the login”: due', 8],
  ['task.modify', { set: { title: 'New' } }, seven, 'Changed #7 “New”: title', 8],
  ['task.done', {}, { short_id: 7, title: 'As answered' }, 'Done #7 “As answered”', 8],
  ['annotation.move', {}, { short_id: 7, to: { short_id: 9, title: 'Other' } }, 'Moved a note to #9 “Other”', 8],
  ['task.triage', { action: 'accept' }, seven, 'Accepted #7 “Fix the login”', 8],
  ['task.triage', { action: 'decline' }, seven, 'Cancelled #7 “Fix the login”', 8],
  ['task.start', { force_claim: true }, seven, 'Started #7 “Fix the login”', null],
  ['task.reopen', {}, seven, 'Reopened #7 “Fix the login”', null],
] as const)('says what %s %j did, with the step it answered', (...[method, params, result, text, step]) => {
  const { it: made } = steps({});
  made.wrote(method, params, { result, step: 8 }, 'Fix the login');
  expect(made.get()).toMatchObject({ text, step, refused: false });
});

it('names a task whose title is not known by its number', () => {
  const { it: made } = steps({});
  made.wrote('task.cancel', {}, { result: seven, step: 8 });
  expect(made.get()?.text).toBe('Cancelled #7');
});

it('says nothing of a write that changed nothing, nor of one the pane has its own words for', () => {
  const { it: made } = steps({});
  made.wrote('annotation.update', {}, { result: seven, step: null });
  made.wrote('annotation.remove', {}, { result: seven, step: 8 });
  made.wrote('task.triage', { action: 'duplicate' }, { result: seven, step: 8 });
  expect(made.get()).toBeNull();
});

it('names what came back, the task, and how many more', async () => {
  const { it: made } = steps({ 'event.revert': () => undone(1, 2, 2, 3) });
  await made.undo();
  expect(made.get()?.text).toBe('Undone: Done #1 “Task 1”, and 2 more tasks');
});

it('counts the task a note went back to and the next occurrence that is gone', async () => {
  const { it: made } = steps({ 'event.revert': () => ({ changes: [change(1, { task: 2 }, 'annotation.move')] }) });
  await made.undo();
  expect(made.get()?.text).toBe('Undone: Moved a note to #1 “Task 1”, and 1 more task');
  const { it: repeats } = steps({ 'event.revert': () => ({ changes: [change(1, { removed_spawn: 3 })] }) });
  await repeats.undo();
  expect(repeats.get()?.text).toBe('Undone: Done #1 “Task 1”, and 1 more task');
});

it('a redo names its operation and can be undone', async () => {
  const answer = { step: 12, op: 'add', tasks: [{ id: ID, short_id: 7, title: 'Fix the login' }], events: [event('reopen')] };
  const { it: made } = steps({ 'event.redo': () => answer });
  await made.redo();
  expect(made.get()).toMatchObject({ text: 'Redone: Added #7 “Fix the login”', step: 12 });
});

it('takes one at a time, in order, and each waits for the writes that are out', async () => {
  let running = 0;
  const { calls, it: made } = steps({
    'event.revert': async () => {
      expect(++running).toBe(1);
      await Promise.resolve();
      running -= 1;
      return undone(1);
    },
    'event.redo': () => ({ step: 1, op: 'done', tasks: [{ id: ID, short_id: 7, title: 'x' }], events: [] }),
  });
  const write = later(undefined);
  void made.hold(write.answer);
  const all = [made.undo(), made.undo(), made.undo(8), made.redo()];
  await settle();
  expect(calls).toEqual([]);
  write.come();
  await Promise.all(all);
  expect(calls).toEqual([['event.revert', {}], ['event.revert', {}], ['event.revert', { step: 8 }], ['event.redo', {}]]);
});

it('a change made after an undo was pressed waits for it, so that undo cannot take it', async () => {
  const first = later(undone(1));
  const { methods, it: made } = steps({ 'event.revert': first.answer, 'task.done': () => ({ short_id: 9, title: 'B' }) });
  const pressed = made.undo();
  const write = made.send('task.done', {});
  const again = made.undo();
  await settle();
  expect(methods()).toEqual(['event.revert']);
  first.come();
  await Promise.all([pressed, write]);
  expect(made.get()?.text).toBe('Done #9 “B”');
  await again;
  expect(methods()).toEqual(['event.revert', 'task.done', 'event.revert']);
});

it('a change that waited is not sent to the store that was opened since', async () => {
  const first = later(undone(1));
  const { methods, it: made } = steps({ 'event.revert': first.answer });
  const pressed = made.undo();
  const write = made.send('task.done', {});
  await settle();
  made.forget();
  first.come();
  await expect(write).rejects.toThrow('Another task file is open');
  await pressed;
  expect(methods()).toEqual(['event.revert']);
});

it('a write that was refused does not hold an undo up; one that got no answer takes it along', async () => {
  const { methods, it: made } = steps({ 'event.revert': () => undone(1), 'task.done': throws(new ApiError('conflict', 'no')), 'task.cancel': lost });
  await expect(made.send('task.done', {})).rejects.toThrow('no');
  await made.undo();
  expect(made.get()?.text).toMatch(/^Undone/);
  const write = made.send('task.cancel', {});
  const pressed = made.undo();
  await expect(write).rejects.toThrow('no answer');
  await pressed;
  expect(methods()).toEqual(['task.done', 'event.revert', 'task.cancel']);
  await made.undo();
  expect(methods().at(-1)).toBe('event.revert');
});

it('says once that nothing is left, and not as an error', async () => {
  const { it: made } = steps({ 'event.revert': throws(new ApiError('not_found', 'there is nothing to undo — every step of yours is undone')) });
  const heard = vi.fn();
  made.subscribe(heard);
  await made.undo();
  await made.undo();
  expect(made.get()).toMatchObject({ text: 'Nothing left to undo.', refused: false });
  expect(heard).toHaveBeenCalledTimes(1);
});

const task = (id: string, short: number, title: string) => ({ id, short_id: short, title });
const LOG = {
  next: 8,
  steps: [
    { step: 9, state: 'undoable', why: null, tasks: [task('other', 3, 'Other'), task(ID, 7, 'Fix the login')], events: [event('modify', {}, 'other'), event('reopen')] },
    { step: 8, state: 'refused', why: 'x', tasks: [task(ID, 7, 'Fix the login')], events: [event('done')] },
    { step: 6, state: 'undo', why: 'x', tasks: [task(ID, 7, 'Fix the login')], events: [event('undo', { reverted_op: 'tag.add' })] },
  ],
};

it.each([
  ['the change in the way, on the task they share', 'conflict', { step: 9 }, 8, 'Reopened #7 “Fix the login” later, so this cannot be undone. Nothing was changed.'],
  ['what stays, and that the key stops there, when the core gives only a sentence', 'conflict', undefined, undefined, 'This cannot be undone: Done #7 “Fix the login”. Nothing was changed. Ctrl+Z cannot go further back than this.'],
  ['no more than that, for a step that is not in the list', 'not_found', undefined, 1, 'This cannot be undone. Nothing was changed.'],
] as const)('a refusal names %s, and no step', async (...[, code, data, step, text]) => {
  const { it: made } = steps({ 'event.revert': throws(new ApiError(code, 'step 9 later changed `x`', { data })), 'event.steps': () => LOG });
  await made.undo(step);
  expect(made.get()).toMatchObject({ text, refused: true, step: null });
});

it('a refused redo names what the undo had taken back; without the list it is still a refusal', async () => {
  const conflict = throws(new ApiError('conflict', 'step 5 cannot be redone'));
  const { it: made } = steps({ 'event.redo': conflict, 'event.steps': () => LOG });
  await made.redo();
  expect(made.get()?.text).toBe('This cannot be redone: Tagged #7 “Fix the login”. Nothing was changed.');
  const { it: blind } = steps({ 'event.redo': conflict, 'event.steps': conflict });
  await blind.redo();
  expect(blind.get()?.text).toBe('This cannot be redone. Nothing was changed.');
});

it('drops the presses that waited behind an undo that got no answer', async () => {
  const { calls, it: made } = steps({ 'event.revert': throws(new ApiError('unavailable', 'no answer', { unanswered: true })) });
  await Promise.all([made.undo(), made.undo()]);
  expect(calls).toHaveLength(1);
  expect(made.get()).toMatchObject({ text: 'no answer', refused: true });
});

it('an undo of the store before that gets no answer drops no press in this one', async () => {
  let fail = (): void => undefined;
  const old = new Promise((_, reject) => (fail = () => reject(new ApiError('unavailable', 'no answer', { unanswered: true }))));
  const answers = [() => old, () => undone(1)];
  const { calls, it: made } = steps({ 'event.revert': () => answers.shift()!() });
  const before = made.undo();
  await settle();
  made.forget();
  const pressed = made.undo();
  fail();
  await Promise.all([before, pressed]);
  expect(calls).toHaveLength(2);
  expect(made.get()?.text).toMatch(/^Undone/);
});

it.each([
  ['is too old', { supports: (): boolean => false, supportsParam: (): boolean => false }, /older than this app/],
  ['is away', { paused: true }, /not connected to the daemon/],
  ['has not said yet what it can', { capabilities: null, supports: (): boolean => false }, /not connected to the daemon/],
] as const)('sends nothing to a daemon that %s, and says so', async (...[, over, text]) => {
  const { calls, it: made } = steps({}, over);
  await made.undo();
  expect(made.get()).toMatchObject({ refused: true });
  expect(made.get()?.text).toMatch(text);
  expect(calls).toEqual([]);
});

it('takes the Undo away when its step is undone elsewhere, and only then', async () => {
  let state = 'refused';
  const { calls, it: made } = steps({ 'event.steps': () => ({ next: null, steps: [{ step: 8, state }] }) });
  await made.recheck();
  expect(calls).toEqual([]);
  made.wrote('task.done', {}, { result: seven, step: 8 });
  await made.recheck();
  expect(made.get()?.step).toBe(8);
  state = 'undone';
  await made.recheck();
  expect(made.get()).toMatchObject({ text: 'Done #7', step: null });
});

it('says nothing of the store that was open before', async () => {
  const { it: made } = steps({ 'event.revert': () => undone(1) });
  const pressed = made.undo();
  made.forget();
  await pressed;
  expect(made.get()).toBeNull();
});
