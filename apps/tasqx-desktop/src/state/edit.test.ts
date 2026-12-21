import { taskDetail } from '../test/scripted';
import { compareRows, draftChanges, isStale, newDraft } from './edit';
import type { EditValues, TaskDraft } from './edit';

const TASK = taskDetail({
  short_id: 4,
  _rev: 7,
  title: 'Ship it',
  project: 'tasqx',
  priority: 'M',
  due: '2026-10-09T00:00:00Z',
});

/** The task's draft with these fields typed in. */
function typed(values: Partial<EditValues>): TaskDraft {
  const draft = newDraft(TASK);
  const edits = Object.fromEntries(Object.keys(values).map((field, at) => [field, at]));
  return { ...draft, values: { ...draft.values, ...values }, edits };
}

describe('newDraft', () => {
  it('starts from the task as read, with that read revision as its base', () => {
    const draft = newDraft(TASK);
    expect(draft).toMatchObject({ shortId: 4, baseRev: 7, known: 7, conflict: false, gone: false });
    expect(draft.values).toEqual(draft.base);
    expect(draft.base).toMatchObject({ title: 'Ship it', project: 'tasqx', priority: 'M', due: '2026-10-09T00:00:00Z', wait: '' });
  });
});

describe('draftChanges', () => {
  it('sends only what the user changed, trimmed, with an emptied field as null', () => {
    const draft = typed({ title: '  Ship it today ', due: '', estimate: '2h' });
    expect(draftChanges(draft)).toEqual({ title: 'Ship it today', due: null, estimate: '2h' });
  });

  it('sends a field that was typed back to what it said: the text decides nothing', () => {
    const draft = typed({ title: 'Ship it ' });
    expect(draftChanges(draft)).toEqual({ title: 'Ship it' });
  });
});

describe('isStale', () => {
  it('is true only when the server holds a newer revision of the same task', () => {
    const draft = newDraft(TASK);
    expect(isStale(draft, TASK)).toBe(false);
    expect(isStale(draft, { ...TASK, _rev: 8 })).toBe(true);
    expect(isStale(draft, { ...TASK, id: 'another', _rev: 9 })).toBe(false);
    expect(isStale(draft, null)).toBe(false);
  });
});

describe('compareRows', () => {
  it('lists every field changed on either side, and flags the ones changed on both', () => {
    const draft = typed({ title: 'Mine', priority: 'H' });
    const server = { ...TASK, _rev: 9, title: 'Theirs', project: 'other' };

    expect(compareRows(draft, server)).toEqual([
      { field: 'title', label: 'Title', yours: 'Mine', server: 'Theirs', clash: true },
      { field: 'project', label: 'Project', yours: 'tasqx', server: 'other', clash: false },
      { field: 'priority', label: 'Priority', yours: 'H', server: 'M', clash: false },
    ]);
  });

  it('shows what the user changed against an unknown server value when the task is gone', () => {
    const draft = typed({ title: 'Mine' });
    expect(compareRows(draft, null)).toEqual([{ field: 'title', label: 'Title', yours: 'Mine', server: null, clash: false }]);
  });
});
