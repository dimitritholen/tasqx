import { screen, waitFor, within } from '@testing-library/react';

import type { Annotation, Check } from '../api/types';
import { baselineScript, harness as openHarness, live as openLive, mount } from '../test/harness';
import { fails, taskDetail, taskList, taskRow } from '../test/scripted';
import type { Script } from '../test/scripted';

/** These tests read the pane, so the window opens the way a user left it: pane open. */
const PANE = { pane: 'open' } as const;
const live = (script: Script, hash?: string) => openLive(script, hash, PANE);
const harness = (script: Script, hash?: string) => openHarness(script, hash, PANE);

const PAGE = taskList([taskRow({ short_id: 1 }), taskRow({ short_id: 2 })], { total: 2 });

/** Annotation ids are UUIDv7: newer sorts above older as text (D142). */
function note(id: string, body: string, created: string): Annotation {
  return { id, body, created };
}

function check(id: string, body: string, state: Check['state'], evidence: string | null): Check {
  return { id, body, state, evidence, position: 1, created: '2026-09-01T09:00:00.000Z', modified: '2026-09-01T09:00:00.000Z' };
}

const DETAIL = taskDetail({
  short_id: 2,
  title: 'Build the dashboard',
  status: 'active',
  priority: 'H',
  project: 'tasqx',
  _rev: 7,
  depends_on: [1, 5],
  blocks: [9],
  unmet_blockers: [{ short_id: 1, title: 'Wire the client' }],
  checks: [
    check('c1', 'the grid renders 50 rows', 'passed', 'TaskTable.test.tsx'),
    check('c2', 'the inspector pages notes', 'open', null),
    check('c3', 'no test is skipped', 'failed', 'one was'),
  ],
  annotations: [note('a1', 'the oldest note', '2026-09-01T09:00:00.000Z'), note('a2', 'the newest note', '2026-09-03T09:00:00.000Z')],
  annotations_total: 3,
  annotations_next_offset: 2,
  annotations_removed: [{ id: 'gone', removed: '2026-09-02T09:00:00.000Z' }],
  git_refs: [
    { id: 'g1', kind: 'branch', ref: 'task/2-dashboard', state: 'merged', created: '2026-09-04T09:00:00.000Z', modified: '2026-09-04T09:00:00.000Z', noted: null },
    {
      id: 'g2',
      kind: 'pr',
      ref: 'https://github.com/o/r/pull/7',
      state: 'merged',
      created: '2026-09-04T09:00:00.000Z',
      modified: '2026-09-04T09:00:00.000Z',
      noted: null,
    },
    { id: 'g3', kind: 'commit', ref: 'abc1234', state: 'merged', created: '2026-09-04T09:00:00.000Z', modified: '2026-09-04T09:00:00.000Z', noted: null },
  ],
});

function inspector(): HTMLElement {
  return screen.getByRole('complementary', { name: 'Inspector' });
}

describe('TaskInspector', () => {
  it('keeps the pane shut while nothing is selected, even when it was left open (D307)', async () => {
    await live(baselineScript(PAGE));
    expect(screen.queryByRole('complementary', { name: 'Inspector' })).not.toBeInTheDocument();
  });

  it('shows the fields and both dependency directions', async () => {
    const it = await live(baselineScript(PAGE, { 'task.get': DETAIL }), '#/tasks?sel=2');

    const panel = inspector();
    expect(within(panel).getByRole('heading', { name: 'Build the dashboard' })).toBeInTheDocument();
    expect(within(panel).getAllByText('#2')).not.toHaveLength(0);
    expect(within(panel).getByText('Project').nextElementSibling).toHaveTextContent('tasqx');
    // Neither says anything about the work; the conflict panel names the revision where it matters.
    expect(within(panel).queryByText('Modified')).toBeNull();
    expect(within(panel).queryByText(/rev 7/)).toBeNull();

    const linked = within(panel).getByRole('region', { name: 'Linked' });
    expect(within(linked).getByRole('button', { name: /#1 Wire the client blocked by/ })).toBeInTheDocument();
    expect(within(linked).getByRole('button', { name: /#9 blocks/ })).toBeInTheDocument();
    // #5 is in depends_on but already done: it is not blocking anything.
    expect(within(linked).getByRole('button', { name: /#5/ })).toHaveTextContent('was blocked by');

    // Clicking a blocker opens that task rather than navigating away.
    await it.user.click(within(linked).getByRole('button', { name: /#1 / }));
    await waitFor(() => expect(window.location.hash).toContain('sel=1'));
    expect(it.transport.calls.at(-1)).toMatchObject({ method: 'task.get', params: { ref: 1 } });
  });

  it('names the holder and the expiry of a live claim, and nothing when there is none (D236)', async () => {
    await live(
      baselineScript(PAGE, {
        'task.get': taskDetail({ ...DETAIL, claimed_by: 'builder-2', claim_expires: '2099-01-01T09:30:00.000Z' }),
      }),
      '#/tasks?sel=2',
    );
    const claimed = within(inspector()).getByText('Claimed').nextElementSibling;
    expect(claimed).toHaveTextContent('builder-2');
    expect(claimed).toHaveTextContent('until');
    expect(claimed?.querySelector('span.mono')).toHaveAttribute('title');
  });

  it('leaves the Claimed row out of an unclaimed task', async () => {
    await live(baselineScript(PAGE, { 'task.get': DETAIL }), '#/tasks?sel=2');
    expect(within(inspector()).queryByText('Claimed')).toBeNull();
  });

  it('colours an overdue Due value the way the table does', async () => {
    await live(
      baselineScript(PAGE, { 'task.get': taskDetail({ ...DETAIL, due: '2020-01-01T00:00:00.000Z' }) }),
      '#/tasks?sel=2',
    );

    const due = within(inspector()).getByText('Due').nextElementSibling;
    expect(due?.firstElementChild).toHaveClass('cell-danger');
  });

  it('marks each check state, says failed in words, and keeps the evidence beside it (D329)', async () => {
    await live(baselineScript(PAGE, { 'task.get': DETAIL }), '#/tasks?sel=2');

    const checks = within(inspector()).getByRole('region', { name: 'Checks' });
    const items = within(checks).getAllByRole('listitem');
    expect(items.map((item) => within(item).getByRole('img').getAttribute('aria-label'))).toEqual(['passed', 'open', 'failed']);
    expect(items[2]).toHaveTextContent('failed');
    expect(within(checks).getByRole('heading')).toHaveTextContent('Checks 1/3');
    expect(items[0]).toHaveTextContent('TaskTable.test.tsx');
  });

  it('lists the branch, the PR and the merge commit git.event recorded (D239)', async () => {
    await live(baselineScript(PAGE, { 'task.get': DETAIL }), '#/tasks?sel=2');

    const git = within(inspector()).getByRole('region', { name: 'Git' });
    const items = within(git)
      .getAllByRole('listitem')
      .map((item) => item.textContent ?? '');
    expect(items).toEqual([
      'branch task/2-dashboard · merged',
      'pr https://github.com/o/r/pull/7 · merged',
      'commit abc1234',
    ]);
  });

  it('lists annotations newest first, with the tombstones the store keeps', async () => {
    await live(baselineScript(PAGE, { 'task.get': DETAIL }), '#/tasks?sel=2');

    const notes = within(inspector()).getByRole('region', { name: /Annotations/ });
    expect(within(notes).getByRole('heading')).toHaveTextContent('Annotations 3');
    const bodies = within(notes)
      .getAllByRole('listitem')
      .map((item) => item.textContent ?? '');
    expect(bodies[0]).toContain('the newest note');
    expect(bodies[1]).toContain('the oldest note');
    expect(bodies[2]).toContain('removed');
    expect(within(notes).getByText('the newest note')).toHaveClass('note-body');
  });

  it('appends the older page when asked for it', async () => {
    const older = taskDetail({
      ...DETAIL,
      annotations: [note('a0', 'an older note', '2026-08-01T09:00:00.000Z'), ...DETAIL.annotations],
      annotations_next_offset: null,
    });
    const it = await live(
      baselineScript(PAGE, {
        'task.get': (params: Record<string, unknown>) => (Number(params['annotations_limit']) > 20 ? older : DETAIL),
      }),
      '#/tasks?sel=2',
    );

    await it.user.click(within(inspector()).getByRole('button', { name: 'Show older' }));

    await waitFor(() => expect(screen.getByText('an older note')).toBeInTheDocument());
    const notes = within(inspector()).getByRole('region', { name: /Annotations/ });
    expect(
      within(notes)
        .getAllByRole('listitem')
        .map((item) => item.textContent ?? ''),
    ).toHaveLength(4);
    expect(within(notes).queryByRole('button', { name: 'Show older' })).toBeNull();
    expect(it.transport.calls.at(-1)?.params).toMatchObject({ ref: 'uuid-2', annotations_limit: 22 });
  });

  it('skeletons while the detail is in flight and never shows the last task as this one', () => {
    const it = harness(baselineScript(PAGE), '#/tasks?sel=2');
    it.store.setRoute({ sel: 2 });
    it.store.startLoading('selected');
    mount(it);

    const panel = inspector();
    expect(panel.querySelector('[aria-busy="true"]')).not.toBeNull();
    expect(panel.querySelectorAll('.skeleton').length).toBeGreaterThan(0);
  });

  it('a task that does not exist is unavailable: the daemon’s words, nothing to act on and no Retry (D307)', async () => {
    let there = true;
    const it = await live(
      baselineScript(PAGE, {
        'task.get': () => (there ? taskDetail({ short_id: 2, title: 'The successor' }) : fails('not_found', 'no task with short id 2')),
      }),
      '#/tasks?sel=2',
    );
    expect(within(inspector()).getByRole('heading', { name: 'The successor' })).toBeInTheDocument();
    there = false;
    // The undo of #1's completion deletes #2, which has no event of its own.
    it.transport.pushEvent({ entity: 'task', op: 'undo', entity_id: 'uuid-1', short_id: 1, _rev: 9 });

    expect(await within(inspector()).findByText('No task #2')).toBeInTheDocument();
    expect(within(inspector()).getByText(/no task with short id 2/)).toBeInTheDocument();
    expect(within(inspector()).queryByRole('button', { name: /Retry|Edit|Start|Done/ })).toBeNull();
    expect(it.store.getRoute().sel).toBe(2);
  });

  it('keeps the daemon’s words when the task cannot be read, and retries', async () => {
    const it = await live(
      baselineScript(PAGE, { 'task.get': fails('internal', 'sqlite: database is locked') }),
      '#/tasks?sel=2',
    );

    const panel = inspector();
    expect(within(panel).getByText('Could not load #2')).toBeInTheDocument();
    expect(within(panel).getByText('internal')).toHaveClass('mono');
    expect(within(panel).getByText(/database is locked/)).toBeInTheDocument();

    it.transport.clearCalls();
    await it.user.click(within(panel).getByRole('button', { name: 'Retry' }));
    await waitFor(() => expect(it.transport.countOf('task.get')).toBe(1));
  });
});
