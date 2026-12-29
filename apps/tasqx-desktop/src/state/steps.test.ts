import { expect, it, vi } from 'vitest';

import type { ApiClient } from '../api/client';
import { ApiError } from '../api/envelope';
import type { TaskDetail } from '../api/types';
import { taskDetail } from '../test/scripted';
import { Steps } from './steps';

/** The class on a client that answers from a table; the screens' tests have the real one. */

const ID = 'task-7';
const seven = (rev: number) => taskDetail({ short_id: 7, id: ID, title: 'Fix the login', _rev: rev });
const event = (op: string, payload: unknown = {}, id = ID) => ({ id: 'e', entity: 'task', entity_id: id, op, payload, ts: '', actor: 'user' });
const undone = (...ids: number[]) => ({ step: 4, changes: ids.map((n) => ({ short_id: n, title: `Task ${n}`, reverted: { op: 'done' }, restored: {} })) });

function steps(answers: Record<string, (params: Record<string, unknown>) => unknown>, now: TaskDetail = seven(2), isNew = true) {
  const calls: [string, unknown][] = [];
  const client = {
    supportsParam: () => isNew,
    supports: () => isNew,
    request: async (method: string, params: Record<string, unknown> = {}) => {
      calls.push([method, params]);
      return answers[method]!(params);
    },
  } as unknown as ApiClient;
  return { calls, it: new Steps(() => client, async () => now) };
}
const throws = (error: ApiError) => () => {
  throw error;
};

it('says what a write did and keeps the step it made', async () => {
  const { it: made } = steps({ 'event.steps': () => ({ steps: [{ step: 9, events: [event('done', {}, 'other')] }, { step: 8, state: 'undoable', events: [event('modify', { due: 'x', before: {} })] }] }) });
  await made.wrote('task.modify', seven(2), 1);
  expect(made.get()).toMatchObject({ text: 'Changed #7 “Fix the login”: due', step: 8, refused: false });
});

it('offers no undo when somebody else changed the task right after, for then the newest step may be theirs', async () => {
  const { it: made } = steps({ 'event.steps': () => ({ steps: [{ step: 9, events: [event('modify')] }] }) }, seven(3));
  await made.wrote('task.modify', seven(2), 1);
  expect(made.get()).toMatchObject({ text: 'Changed #7 “Fix the login”', step: null });
});

it('says nothing of a write that changed nothing, nor of one the pane has its own words for', async () => {
  const { it: made } = steps({ 'event.steps': () => ({ steps: [{ step: 9, events: [event('start')] }] }) }, seven(1));
  await made.wrote('task.start', seven(1), 1);
  await made.wrote('annotation.remove', seven(1), 0);
  expect(made.get()).toBeNull();
});

it('a write whose step could not be read is still said to be saved', async () => {
  const { it: made } = steps({ 'event.steps': throws(new ApiError('internal', 'the store is busy')) });
  await made.wrote('task.done', seven(2), 1);
  expect(made.get()).toMatchObject({ text: 'Done #7 “Fix the login”. Undo is not offered here: the store is busy', step: null, refused: false });
});

it('names what came back, the task, and how many more', async () => {
  const { it: made } = steps({ 'event.revert': () => undone(1, 2, 2, 3) });
  await made.undo();
  expect(made.get()?.text).toBe('Undone: Done #1 “Task 1”, and 2 more tasks');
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
  let land = (): void => undefined;
  const write = made.hold(new Promise<void>((done) => (land = done)));
  const all = [made.undo(), made.undo(), made.undo(8), made.redo()];
  await Promise.resolve();
  expect(calls).toEqual([]);
  land();
  await Promise.all([write, ...all]);
  expect(calls).toEqual([['event.revert', {}], ['event.revert', {}], ['event.revert', { step: 8 }], ['event.redo', {}]]);
});

it('a write that failed does not hold an undo up', async () => {
  const { it: made } = steps({ 'event.revert': () => undone(1) });
  await expect(made.hold(Promise.reject(new Error('no')))).rejects.toThrow('no');
  await made.undo();
  expect(made.get()?.text).toMatch(/^Undone/);
});

it('offers no undo of a step that the core never takes back, such as a reopen', async () => {
  const { it: made } = steps({ 'event.steps': () => ({ steps: [{ step: 9, state: 'refused', events: [event('reopen')] }] }) });
  await made.wrote('task.reopen', seven(2), 1);
  expect(made.get()).toMatchObject({ text: 'Reopened #7 “Fix the login”', step: null, refused: false });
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
  ['what stays, when the core gives only a sentence', 'conflict', undefined, undefined, 'This cannot be undone: Done #7 “Fix the login”. Nothing was changed.'],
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

it('sends nothing to a daemon without steps, and says so', async () => {
  const { calls, it: made } = steps({}, seven(2), false);
  await made.undo();
  expect(made.get()).toMatchObject({ refused: true });
  expect(made.get()?.text).toMatch(/older than this app/);
  await made.wrote('task.done', seven(2), 1);
  expect(made.get()).toMatchObject({ text: 'Done #7 “Fix the login”', step: null });
  expect(calls).toEqual([]);
});

it('says nothing of the store that was open before', async () => {
  const { it: made } = steps({ 'event.revert': () => undone(1) });
  const pressed = made.undo();
  made.forget();
  await pressed;
  expect(made.get()).toBeNull();
});
