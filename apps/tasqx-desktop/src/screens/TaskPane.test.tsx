import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';

import type { Annotation, Check, TaskDetail } from '../api/types';
import { baselineScript, live as openLive } from '../test/harness';
import type { Harness } from '../test/harness';
import { EDIT_CAPABILITIES, fails, graphEdge, graphNode, graphResult, taskDetail, taskList, taskRow } from '../test/scripted';
import type { Script } from '../test/scripted';

/**
 * The task pane as a place to work in (D329): what it keeps, where focus goes,
 * which keys it answers and what it offers while the daemon is away.
 */

const PAGE = taskList([taskRow({ short_id: 1 }), taskRow({ short_id: 2 })], { total: 2 });
const EPOCH = '2026-09-01T09:00:00.000Z';

const CAPABILITIES = {
  ...EDIT_CAPABILITIES,
  methods: [...EDIT_CAPABILITIES.methods, 'graph.query'],
  params: { ...EDIT_CAPABILITIES.params, 'graph.query': ['root', 'depth', 'relation_types'] },
};

function check(id: string, body: string, state: Check['state'] = 'open'): Check {
  return { id, body, state, evidence: null, position: 1, created: EPOCH, modified: EPOCH };
}

function note(id: string, body: string): Annotation {
  return { id, body, created: EPOCH };
}

const DETAIL = taskDetail({ short_id: 2, title: 'Ship the pricing page', project: 'website', _rev: 7 });

/** A daemon whose copy of #2 the test can move. */
function daemon(overrides: Script = {}): { script: Script; server: { task: TaskDetail } } {
  const server = { task: DETAIL };
  const script = baselineScript(PAGE, {
    'core.capabilities': CAPABILITIES,
    'graph.query': graphResult('task:uuid-2', [], []),
    'task.get': (params: Record<string, unknown>) =>
      params['ref'] === 2 ? server.task : taskDetail({ short_id: Number(params['ref']), title: `Task ${String(params['ref'])}` }),
    ...overrides,
  });
  return { script, server };
}

function open(script: Script, hash = '#/tasks?sel=2'): Promise<Harness> {
  return openLive(script, hash, { pane: 'open' });
}

function pane(): HTMLElement {
  return screen.getByRole('complementary', { name: 'Inspector' });
}

const button = (name: string | RegExp) => within(pane()).getByRole('button', { name });
const title = () => within(pane()).getByRole('heading', { level: 2 });
const composer = (id = 2) => within(pane()).getByLabelText(`Add an annotation to #${id}`);
const changed = (it: Harness, op = 'modify') =>
  it.transport.pushEvent({ op, entity: 'task', entity_id: 'uuid-2', short_id: 2, _rev: 8 });

describe('what the pane says', () => {
  it('leads with the task, how it stands and only the facts it has', async () => {
    const { script, server } = daemon();
    server.task = { ...DETAIL, priority: 'H', urgency: 18.2, tags: ['launch'], estimate: 'PT6H' };
    await open(script);
    expect(within(pane()).getByText('#2')).toBeInTheDocument();
    expect(title()).toHaveTextContent('Ship the pricing page');
    expect(within(pane()).getByText('pending')).toHaveClass('chip');
    expect(within(pane()).getByRole('meter', { name: 'Urgency' })).toHaveAttribute('aria-valuetext', 'H 18.2');
    expect(within(pane()).getByText('Estimate').nextElementSibling).toHaveTextContent('6h');
    expect(within(pane()).getByText('Tags').nextElementSibling).toHaveTextContent('+launch');
    for (const absent of ['Due', 'Scheduled', 'Wait']) expect(within(pane()).queryByText(absent)).toBeNull();
  });

  it('counts the current run apart from the tracked total, which holds it already', async () => {
    const { script, server } = daemon();
    const started = new Date(Date.now() - 12 * 60_000).toISOString();
    server.task = { ...DETAIL, status: 'active', active_since: started, tracked: 'PT15M3S' };
    await open(script);
    expect(within(pane()).getByText('Running 12m')).toHaveClass('chip-run');
    expect(within(pane()).getByText('Tracked').nextElementSibling).toHaveTextContent('15m · this run 12m');
  });

  it('names both ends of a dependency and a stored link by title, each opening what it names', async () => {
    const root = 'task:uuid-2';
    const { script, server } = daemon({
      'graph.query': graphResult(
        root,
        [
          graphNode(root, { short_id: 2 }),
          graphNode('task:uuid-1', { short_id: 1, label: 'Renew the certificate' }),
          graphNode('task:uuid-5', { short_id: 5, label: 'Settle the tiers' }),
          graphNode('task:uuid-9', { short_id: 9, label: 'Accessibility pass' }),
          graphNode('memory:m1', { label: 'pricing-page-decisions' }),
          graphNode('memory:m2', { label: 'an older ruling' }),
        ],
        [
          graphEdge(root, 'memory:m1', { id: 'link:l1', relation: 'implements_decision', source: 'links' }),
          graphEdge('memory:m2', root, { id: 'link:l2', relation: 'supersedes', source: 'links' }),
          // Between two neighbours: the graph answers it, and it is not this task's.
          graphEdge('memory:m1', 'memory:m2', { id: 'link:l3', source: 'links' }),
        ],
      ),
    });
    server.task = { ...DETAIL, depends_on: [5, 1], blocks: [9], unmet_blockers: [{ short_id: 1, title: 'Renew the certificate' }] };
    const it = await open(script);

    const linked = within(pane()).getByRole('region', { name: 'Linked' });
    await within(linked).findByText('pricing-page-decisions');
    expect(within(linked).getAllByRole('listitem').map((row) => row.textContent?.trim())).toEqual([
      '#1 Renew the certificate blocked by',
      '#9 Accessibility pass blocks',
      '#5 Settle the tiers was blocked by',
      'pricing-page-decisions implements',
      'an older ruling superseded by',
    ]);
    expect(it.transport.calls.find((call) => call.method === 'graph.query')?.params).toMatchObject({ root, depth: 1 });

    await it.user.click(within(linked).getByRole('button', { name: /Renew the certificate/ }));
    await waitFor(() => expect(window.location.hash).toContain('sel=1'));
  });

  it('keeps the dependencies and says so when the graph cannot be read', async () => {
    const { script, server } = daemon({ 'graph.query': fails('internal', 'sqlite: database is locked') });
    server.task = { ...DETAIL, blocks: [9] };
    const it = await open(script);
    const linked = within(pane()).getByRole('region', { name: 'Linked' });
    expect(await within(linked).findByRole('alert')).toHaveTextContent('internal sqlite: database is locked');
    expect(within(linked).getByRole('button', { name: /#9/ })).toBeInTheDocument();
    it.transport.script['graph.query'] = graphResult('task:uuid-2', [graphNode('task:uuid-9', { short_id: 9, label: 'Accessibility pass' })], []);
    await it.user.click(within(linked).getByRole('button', { name: 'Retry' }));
    expect(await within(linked).findByText(/Accessibility pass/)).toBeInTheDocument();
    expect(within(linked).queryByRole('alert')).toBeNull();
  });
});

describe('what was typed', () => {
  it('stays with the task it was typed for, and is not sent to the next one', async () => {
    const { script } = daemon({ 'annotation.add': { short_id: 2 } });
    const it = await open(script);
    await it.user.type(composer(), 'about the pricing page');

    await act(() => it.store.selectTask(1));
    expect(composer(1)).toHaveValue('');
    await act(() => it.store.selectTask(2));
    expect(composer()).toHaveValue('about the pricing page');
    expect(it.transport.countOf('annotation.add')).toBe(0);
  });

  it('is kept when the write is refused, and cleared when it lands', async () => {
    const { script } = daemon({ 'annotation.add': fails('bad_request', 'annotation body is empty') });
    const it = await open(script);
    await it.user.type(composer(), 'first finding{Enter}');
    expect(await within(pane()).findByRole('alert')).toHaveTextContent('bad_request annotation body is empty');
    expect(composer()).toHaveValue('first finding');
    it.transport.script['annotation.add'] = { short_id: 2 };
    await it.user.type(composer(), '{Enter}');
    await waitFor(() => expect(composer()).toHaveValue(''));
  });

  it('is cleared by a write that landed even when the re-read after it fails', async () => {
    // Said as a failed write it would be pressed again, and the note added twice.
    let reads = 0;
    const { script } = daemon({
      'annotation.add': { short_id: 2 },
      'task.get': () => (reads++ === 0 ? DETAIL : fails('internal', 'sqlite: database is locked')),
    });
    const it = await open(script);
    await it.user.type(composer(), 'written once{Enter}');
    await waitFor(() => expect(composer()).toHaveValue(''));
    expect(within(pane()).queryByRole('alert')).toBeNull();
    expect(it.transport.countOf('annotation.add')).toBe(1);
  });

  it('sends on Enter, breaks the line on Shift+Enter, and leaves an input method alone', async () => {
    const { script } = daemon({ 'annotation.add': { short_id: 2 } });
    const it = await open(script);
    await it.user.type(composer(), 'one{Shift>}{Enter}{/Shift}two');
    fireEvent.keyDown(composer(), { key: 'Enter', isComposing: true });
    expect(it.transport.countOf('annotation.add')).toBe(0);
    await it.user.type(composer(), '{Enter}');
    await waitFor(() => expect(it.transport.countOf('annotation.add')).toBe(1));
    expect(it.transport.calls.find((call) => call.method === 'annotation.add')?.params).toEqual({ ref: 2, body: 'one\ntwo' });
  });
});

describe('a refresh under the reader', () => {
  it('keeps the older annotations they asked for', async () => {
    const all = Array.from({ length: 25 }, (_, at) => note(`n${String(at).padStart(2, '0')}`, `note ${at}`));
    const { script } = daemon({
      'task.get': (params: Record<string, unknown>) => {
        const limit = Number(params['annotations_limit']);
        const offset = Number(params['annotations_offset'] ?? 0);
        const page = all.slice(Math.max(0, 25 - offset - limit), 25 - offset);
        const next = offset + page.length;
        return { ...DETAIL, annotations: page, annotations_total: 25, annotations_next_offset: next < 25 ? next : null };
      },
    });
    const it = await open(script);
    await it.user.click(button('Show older'));
    expect(await within(pane()).findByText('note 0')).toBeInTheDocument();
    const reads = it.transport.countOf('task.get');
    changed(it, 'annotation.update');
    await waitFor(() => expect(it.transport.countOf('task.get')).toBeGreaterThan(reads));
    await act(async () => undefined);
    expect(within(pane()).getByText('note 0')).toBeInTheDocument();
  });
});

describe('focus in the pane', () => {
  it('moves to the button that takes the pressed one’s place', async () => {
    const { script, server } = daemon({
      'task.start': () => {
        server.task = { ...DETAIL, status: 'active', active_since: EPOCH, _rev: 8 };
        return { short_id: 2 };
      },
    });
    const it = await open(script);
    await it.user.click(button('Start #2'));
    await waitFor(() => expect(button('Stop #2')).toHaveFocus());
  });

  it('goes to the next item when the focused one leaves, not to the top of the window', async () => {
    const { script, server } = daemon();
    server.task = { ...DETAIL, checks: [check('c1', 'first'), check('c2', 'second')] };
    const it = await open(script);
    button('Mark passed: first').focus();
    server.task = { ...DETAIL, _rev: 8, checks: [check('c2', 'second')] };
    changed(it, 'check.remove');
    await waitFor(() => expect(within(pane()).queryByText('first')).toBeNull());
    await waitFor(() => expect(button('Mark passed: second')).toHaveFocus());
  });

  it('lands on the title of a task opened from a link, and stays in the list when the list moved the selection', async () => {
    const { script, server } = daemon();
    server.task = { ...DETAIL, blocks: [1] };
    const it = await open(script);
    await it.user.click(within(pane()).getByRole('button', { name: /#1/ }));
    await waitFor(() => expect(title()).toHaveTextContent('Task 1'));
    await waitFor(() => expect(title()).toHaveFocus());

    const row = screen.getAllByRole('row').find((candidate) => candidate.dataset['shortId'] === '2')!;
    await it.user.click(row);
    await waitFor(() => expect(title()).toHaveTextContent('Ship the pricing page'));
    expect(row).toHaveFocus();
  });

  it('opens the edit form in its first field and gives focus back to Edit', async () => {
    const { script } = daemon();
    const it = await open(script);
    await it.user.click(button('Edit'));
    expect(within(pane()).getByLabelText('Title')).toHaveFocus();
    await it.user.click(button('Discard'));
    expect(button('Edit')).toHaveFocus();
  });
});

describe('keys in the pane', () => {
  it('e edits and a annotates, from the pane and from the row it shows', async () => {
    const { script } = daemon();
    const it = await open(script);
    const row = screen.getAllByRole('row').find((candidate) => candidate.dataset['shortId'] === '2')!;
    row.focus();
    await it.user.keyboard('a');
    expect(composer()).toHaveFocus();
    // Typing is not a command: e, s and d are letters in the field.
    await it.user.keyboard('desk');
    expect(composer()).toHaveValue('desk');
    expect(within(pane()).queryByRole('form', { name: 'Edit #2' })).toBeNull();
    row.focus();
    await it.user.keyboard('e');
    expect(within(pane()).getByLabelText('Title')).toHaveFocus();
  });

  it('e on another task’s row does not edit the one in the pane', async () => {
    const { script } = daemon();
    const it = await open(script);
    screen.getAllByRole('row').find((candidate) => candidate.dataset['shortId'] === '1')!.focus();
    await it.user.keyboard('e');
    expect(within(pane()).queryByRole('form', { name: /Edit/ })).toBeNull();
  });

  it('d in the pane presses its Done, so a refusal is shown', async () => {
    const { script } = daemon({ 'task.done': fails('conflict', 'task 2 is blocked by #1') });
    const it = await open(script);
    button('Edit').focus();
    await it.user.keyboard('d');
    expect(await within(pane()).findByRole('alert')).toHaveTextContent('conflict task 2 is blocked by #1');
    expect(it.transport.countOf('task.done')).toBe(1);
  });

  it('the ••• menu moves with the arrows, opens a section’s field, and Esc closes it alone', async () => {
    const { script } = daemon({ 'check.add': { short_id: 2 } });
    const it = await open(script);
    const more = button('More actions for #2');
    await it.user.click(more);
    const menu = within(pane()).getByRole('menu');
    expect(within(menu).getByRole('menuitem', { name: 'Add a check' })).toHaveFocus();
    await it.user.keyboard('{ArrowDown}');
    expect(within(menu).getByRole('menuitem', { name: 'Add a blocker' })).toHaveFocus();
    // A letter at the menu is not a command for the task behind it.
    await it.user.keyboard('d');
    expect(it.transport.countOf('task.done')).toBe(0);
    await it.user.keyboard('{Escape}');
    expect(within(pane()).queryByRole('menu')).toBeNull();
    expect(more).toHaveFocus();

    await it.user.click(more);
    await it.user.keyboard('{Enter}');
    const field = await within(pane()).findByLabelText('New check');
    expect(field).toHaveFocus();
    await it.user.keyboard('it holds{Enter}');
    await waitFor(() => expect(it.transport.countOf('check.add')).toBe(1));
    await it.user.keyboard('{Escape}');
    expect(within(pane()).queryByLabelText('New check')).toBeNull();
    expect(button('Add a check')).toHaveFocus();
    expect(pane()).toBeInTheDocument();
  });
});

describe('while offline', () => {
  /** Close the socket and keep the daemon away. */
  async function goOffline(it: Harness): Promise<void> {
    it.transport.script['core.capabilities'] = fails('internal', 'no daemon');
    await act(async () => {
      it.transport.pushClose('daemon stopped');
    });
    await waitFor(() => expect(it.controller.getState().status).not.toBe('live'));
  }

  it('shows every control it had, paused, and keeps what was typed', async () => {
    const { script, server } = daemon();
    server.task = { ...DETAIL, checks: [check('c1', 'first')] };
    const it = await open(script);
    await it.user.type(composer(), 'half a thought');
    await goOffline(it);
    for (const name of ['Start #2', 'Done', 'Edit', 'More actions for #2', 'Add a check', 'Mark passed: first']) {
      expect(button(name)).toBeDisabled();
    }
    expect(composer()).toHaveValue('half a thought');
    expect(composer()).toHaveAttribute('readonly');
    expect(within(pane()).getByText(/Paused while offline/)).toBeInTheDocument();
    it.transport.clearCalls();
    await it.user.type(composer(), '{Enter}');
    expect(it.transport.countOf('annotation.add')).toBe(0);
  });

  it('keeps an edit in progress and does not offer to save it', async () => {
    const { script } = daemon();
    const it = await open(script);
    await it.user.click(button('Edit'));
    await it.user.type(within(pane()).getByLabelText('Title'), ' v2');
    await goOffline(it);
    expect(within(pane()).getByLabelText('Title')).toHaveValue('Ship the pricing page v2');
    expect(within(pane()).getByLabelText('Title')).toHaveAttribute('readonly');
    expect(button('Save')).toBeDisabled();
  });
});
