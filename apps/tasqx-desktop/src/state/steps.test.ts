import { expect, it } from 'vitest';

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

it('says what was done to several tasks with their number', () => {
  const { it: made } = steps({});
  for (const [method, text] of [['task.done', 'Done 3 tasks'], ['task.cancel', 'Cancelled 3 tasks'], ['tag.add', 'Changed 3 tasks: tags']]) {
    made.wrote('task.bulk', { changes: [{ method, params: {} }] }, { result: { count: 3 }, step: 8 });
    expect(made.get()).toMatchObject({ text, step: 8, refused: false });
  }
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
  expect(made.get()?.text).toBe('Undone: Done 3 tasks');
});

const all = { fields: { due: null, priority: 'H', project: 'x', before: {}, after: {} } };
it.each([
  ['several tasks', [change(3, all, 'modify'), change(2, all, 'modify'), change(3, {}, 'tag.add'), change(2, {}, 'tag.add')], 'Changed 2 tasks: tags, project, priority, due'],
  ['one task', [change(3, { fields: { due: null } }, 'modify'), change(3, {}, 'tag.remove'), change(3, {}, 'tag.add')], 'Changed #3 “Task 3”: tags, due'],
  ['the tags of several tasks', [change(3, {}, 'tag.add'), change(2, {}, 'tag.add')], 'Changed 2 tasks: tags'],
  ['the tags of one task', [change(3, {}, 'tag.add')], 'Tagged #3 “Task 3”'],
  ['the fields of one task', [change(3, { fields: { due: null, project: 'x' } }, 'modify')], 'Changed #3 “Task 3”: project, due'],
  ['one task that had the tag', [change(3, { fields: { priority: 'H' } }, 'modify'), change(3, { removed: [] }, 'tag.add')], 'Changed #3 “Task 3”: priority'],
  ['tasks of which one had the tag', [change(3, { removed: [] }, 'tag.add'), change(2, { removed: ['wall'] }, 'tag.add')], 'Changed 2 tasks: tags'],
  ['tasks that all had the tag', [change(3, { removed: [] }, 'tag.add'), change(2, { removed: [] }, 'tag.add')], 'Changed 2 tasks: tags'],
  ['three kinds, one of them no edit', [change(3, {}, 'tag.add'), change(3, {}, 'done'), change(2, { fields: { priority: 'H' } }, 'modify')], 'Tagged #3 “Task 3”, and 1 more task'],
  ['one task that ended another', [change(3, {}, 'start'), change(2, {}, 'stop')], 'Started #3 “Task 3”, and 1 more task'],
])('an undo and a redo of %s name every kind of change in it', async (_, changes, text) => {
  const tasks = [...new Set(changes.map((each) => each.short_id))].map((id) => ({ id: `t${id}`, short_id: id, title: `Task ${id}` }));
  const events = changes.map(({ short_id: id, reverted: { op }, restored }) => event(op, restored['fields'] ?? { added: restored['removed'] }, `t${id}`)).reverse();
  const { it: made } = steps({ 'event.revert': () => ({ step: 4, changes }), 'event.redo': () => ({ step: 5, op: changes[0]!.reverted.op, tasks, events }) });
  await made.undo();
  expect(made.get()?.text).toBe(`Undone: ${text}`);
  await made.redo();
  expect(made.get()?.text).toBe(`Redone: ${text}`);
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
  const heard = new Set<unknown>();
  made.subscribe(() => heard.add(made.get()));
  await made.undo();
  await made.undo();
  expect(made.get()).toMatchObject({ text: 'Nothing left to undo.', refused: false });
  // Nothing, and then one message: said again it would be another one.
  expect([...heard]).toEqual([null, made.get()]);
});

const LATER = 'step 9 later changed what step 8 changed on #4 (`done`, then `reopen`), so undoing step 8 would undo that too. Nothing was changed.';
it.each([
  ['the task of a later change, that it gives', LATER, { step: 9 }, 8, '#4 was changed again after that, so this cannot be undone. Nothing was changed.'],
  ['a later change of a sync, without a task when there is none in it', 'it changed', { step: null }, 8, 'The task was changed again after that, so this cannot be undone. Nothing was changed.'],
  ['nothing else for a button', 'step 8 holds `reopen`', undefined, 8, 'This cannot be undone. Nothing was changed.'],
  ['that the key stops there', 'step 8 holds `reopen` on #4', undefined, undefined, 'Your last change cannot be undone, and Ctrl+Z does not skip it. Nothing was changed.'],
] as const)('a refusal says %s', async (...[, message, data, step, text]) => {
  const { methods, it: made } = steps({ 'event.revert': throws(new ApiError('conflict', message, data && { data })) });
  await made.undo(step);
  expect(made.get()).toMatchObject({ text, refused: true, step: null });
  expect(methods()).toEqual(['event.revert']);
});

it('a refused redo says so', async () => {
  const { it: made } = steps({ 'event.redo': throws(new ApiError('conflict', 'step 5 cannot be redone')) });
  await made.redo();
  expect(made.get()?.text).toBe('This cannot be redone. Nothing was changed.');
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

it('a redo of repeating tasks counts them, and not the occurrences that follow', async () => {
  const tasks = [1, 2, 3, 4].map((n) => ({ id: `t${n}`, short_id: n, title: `Task ${n}` }));
  const events = [event('done', {}, 't1'), event('add', { spawned_from: 't1' }, 't3'), event('done', {}, 't2'), event('add', { spawned_from: 't2' }, 't4')];
  const { it: made } = steps({ 'event.redo': () => ({ step: 5, op: 'done', tasks, events }) });
  await made.redo();
  expect(made.get()?.text).toBe('Redone: Done 2 tasks');
});
