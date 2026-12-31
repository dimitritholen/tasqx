import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

import { STALE_AFTER } from '../api/changes';
import type { EventRow } from '../api/types';
import { activityItems, activityLine, tasksToAsk } from './activity';

const UUID = '019b4075-1111-7000-8000-000000000001';
const ev = (op: string, payload: EventRow['payload'] = null, entity = 'task'): EventRow => ({
  id: 'e', entity, entity_id: UUID, op, payload, ts: '2026-12-21T10:00:00Z', actor: null,
});
const NAMES = { tasks: new Map([[UUID, 6]]), projects: new Map([[UUID, 'alpha']]) };
const NONE = { tasks: new Map(), projects: new Map() };

describe('activityLine', () => {
  it.each([
    ['done', null, 'Done #6'],
    ['start', null, 'Started #6'],
    ['annotation.add', { body: 'x' }, 'Annotated #6'],
    ['modify', { due: null, title: 'x', before: { title: 'y' }, after: { title: 'x' } }, 'Changed #6: due, title'],
    ['cancel', { from: 'pending' }, 'Cancelled #6'],
  ])('%s reads as a sentence that names the task by its short id', (op, payload, line) => {
    expect(activityLine(ev(op, payload), NAMES).text).toBe(line);
  });

  it('a task that no longer exists is said to be gone, never named by its uuid (task 104)', () => {
    const gone = { ...NONE, tasks: new Map([[UUID, null]]) };
    expect(activityLine(ev('add'), gone).text).toBe('Added a removed task');
  });

  it('a task whose id is still being read is a task, not a timestamp', () => {
    expect(activityLine(ev('add'), NONE).text).toBe('Added a task');
  });

  it('a task whose id could not be read says so', () => {
    const failed = { ...NONE, tasks: new Map([[UUID, 'unread' as const]]) };
    expect(activityLine(ev('done'), failed).text).toBe('Done a task (its number could not be read)');
  });

  it('names a note, a project and a memory doc by what they are called', () => {
    expect(activityLine(ev('note.add', { short_id: 4 }, 'note'), NONE).text).toBe('Captured note #4');
    expect(activityLine(ev('create', { name: 'beta' }, 'project'), NONE).text).toBe('Created project beta');
    expect(activityLine(ev('archive', null, 'project'), NAMES).text).toBe('Archived project alpha');
    expect(activityLine(ev('memory.add', { title: 'Ruling' }, 'doc'), NONE).text).toBe('Remembered Ruling');
  });

  it('has words for every op this build knows, and spells out one it does not', () => {
    for (const [entity, ops] of Object.entries(STALE_AFTER)) {
      for (const op of Object.keys(ops)) {
        const { text } = activityLine(ev(op, null, entity), NAMES);
        expect(text, `${entity} ${op}`).toMatch(/^[A-Z]/);
        expect(text, `${entity} ${op}`).not.toContain(UUID.slice(0, 8));
        expect(text, `${entity} ${op}`).not.toMatch(/[a-z][._][a-z]/);
      }
    }
    expect(activityLine(ev('teleport'), NAMES).text).toBe('teleport #6');
  });
});

describe('activityItems', () => {
  const [done, imported] = [ev('done'), ev('import')];
  it('puts imports that follow each other in one item, and leaves a single one alone', () => {
    const items = activityItems([imported, imported, done, imported], 20);
    expect(items.map((item) => item.events.length)).toEqual([2, 1, 1]);
    expect(items[0]!.more).toBe(false);
  });

  it('a group that reaches the end of a full tail may go on past it', () => {
    expect(activityItems([done, imported, imported], 3).at(-1)).toMatchObject({ events: [imported, imported], more: true });
  });

  it.each(['annotation.remove', 'cancel', 'stop'])('an undo is one item, without the %s it wrote beside itself', (op) => {
    const [undo, own] = [ev('undo', { reverted: 'n' }), ev(op, { id: 'x' })];
    const beside = ev(op, { id: 'x', undoes: 'n' });
    expect(activityItems([undo, beside, own], 20).map((item) => item.events)).toEqual([[undo], [own]]);
  });

  const at = (op: string, step: number | null, task = 'a') => ({ ...ev(op), entity_id: task, step });

  it('an undo of a step is one item with each task once, and two undos are two', () => {
    const undo = (step: number | null, task = 'a') => at('undo', step, task);
    const [tag, priority, other, before] = [undo(9), undo(9), undo(9, 'b'), undo(8)];
    expect(activityItems([tag, priority, other, before], 20).map((item) => item.events)).toEqual([[tag, other], [before]]);
    // An older daemon does not say, so each stands for itself.
    expect(activityItems([undo(null), undo(null)], 20)).toHaveLength(2);
  });

  it('what one step did to several tasks is one item, which may go on past a full tail', () => {
    const [a, b, c, own, older] = [at('done', 9), at('done', 9, 'b'), at('done', 9, 'c'), at('modify', 9), at('done', 8, 'b')];
    expect(activityItems([a, b, c, own, older], 20)).toEqual([
      { events: [a, b, c], more: false },
      { events: [own], more: false },
      { events: [older], more: false },
    ]);
    expect(activityItems([older, a, b, c], 4).at(-1)).toEqual({ events: [a, b, c], more: true });
    expect(activityItems([at('done', null), at('done', null, 'b')], 20)).toHaveLength(2);
  });

  it('the next occurrence goes with the completion that made it, and an add of its own stays a line', () => {
    const next = (from: string, task: string) => ({ ...at('add', 9, task), payload: { spawned_from: from } });
    const [plain, repeating, own] = [at('done', 9), at('done', 9, 'b'), at('add', 8, 'd')];
    expect(activityItems([plain, next('b', 'c'), repeating, own], 20).map((item) => item.events)).toEqual([[plain, repeating], [own]]);
    // Its completion is not in the tail, so nothing else says that it was made.
    const alone = next('gone', 'c');
    expect(activityItems([alone, own], 20).map((item) => item.events)).toEqual([[alone], [own]]);
  });

  it('fields and tags that one step changed are one line, that names them all', () => {
    const of = (id: number, op: string, payload: object) => ({ ...ev(op, payload as EventRow['payload']), entity_id: `t${id}`, step: 4 });
    const both = (id: number) => [of(id, 'modify', { due: 'x', before: {}, after: {} }), of(id, 'tag.remove', { tags: [], removed: ['a'] }), of(id, 'tag.add', { tags: ['b'], added: ['b'] })];
    const items = activityItems([...both(2), ...both(1)], 20);
    expect(items).toHaveLength(1);
    expect(items[0]!.events).toHaveLength(2);
    expect(activityLine(items[0]!.events[0]!, { ...NAMES, tasks: new Map([['t2', 2]]) }, ' and 1 more task').text).toBe('Changed #2 and 1 more task: tags, due');
  });

  it('does not mix kinds', () => {
    expect(activityItems([imported, imported, ev('import', null, 'note')], 20)).toHaveLength(2);
  });
});

it('asks once for each task it cannot name yet', () => {
  const named = { ...ev('import', { short_id: 9 }), entity_id: 'x' };
  expect(tasksToAsk([ev('add'), ev('done'), named, ev('create', null, 'project')], new Map())).toEqual([UUID]);
  expect(tasksToAsk([ev('add')], new Map([[UUID, null]]))).toEqual([]);
});

it('asks again for every task in a tail with an undo in it, and for one that is doubted', () => {
  const named = { ...ev('add', { short_id: 9 }), entity_id: 'x' };
  expect(tasksToAsk([ev('undo'), named], NAMES.tasks)).toEqual([UUID, 'x']);
  expect(tasksToAsk([ev('done'), named], NAMES.tasks, new Set(['x']))).toEqual(['x']);
});

it('a task that is gone is not named by the number its event was written with', () => {
  expect(activityLine(ev('add', { short_id: 9 }), { ...NONE, tasks: new Map([[UUID, null]]) })).toMatchObject({ text: 'Added a removed task', task: null });
});

it('the screens never cut a uuid down to its timestamp again', () => {
  const source = readFileSync(resolve(process.cwd(), 'src/screens/DashboardScreen.tsx'), 'utf8');
  expect(source).not.toMatch(/entity_id\.slice/);
});
