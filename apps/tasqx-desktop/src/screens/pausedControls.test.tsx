import { act, cleanup, fireEvent, screen, waitFor, within } from '@testing-library/react';

import { everything, LOADED } from '../test/everything';
import { live } from '../test/harness';
import type { Harness } from '../test/harness';
import { changeElsewhere, memoryDaemon, openDoc, pane as inPane, RUNBOOK, sentTo } from '../test/memory';
import { bringBack, cutOff, notice, tick, visit } from '../test/offline';
import { noteRow } from '../test/scripted';

/** No screen offers or sends a write while the daemon is away, what was typed waits, and one line says so (#127). */

const main = () => screen.getByRole('main');
const pane = () => screen.getByRole('complementary', { name: 'Inspector' });

/** The buttons, fields and choices that can be used now, by name, in the screen or its pane. */
function usable(where: HTMLElement): string[] {
  const names = within(where)
    .queryAllByRole('button')
    .filter((each) => !each.matches(':disabled') && each.closest('[role="region"][aria-label="Offline"]') === null)
    .map((each) => (each.getAttribute('aria-label') ?? each.textContent ?? '').trim());
  return [...new Set(names)].sort();
}

/** Every name a control that changes the store has. */
const WRITES =
  /^(New|Create|Add|Save|Start|Stop|Done|Reopen|Edit|Remove|Confirm|Archive|Unarchive|Promote|Set default|Accept|Decline|Duplicate|Mark|Move|Cancel task|More actions|Passed|Import|Refresh|I have read)/;

const OPENED: { hash: string; loaded: () => Promise<unknown>; select?: () => HTMLElement; ready: string }[] = [
  { hash: '#/tasks?sel=2', loaded: LOADED.tasks, ready: 'Edit' },
  { hash: '#/dashboard?sel=2', loaded: LOADED.dashboard, ready: 'Edit' },
  { hash: '#/triage?sel=5', loaded: LOADED.triage, ready: 'Accept' },
  { hash: '#/projects', loaded: LOADED.projects, ready: 'New project' },
  { hash: '#/memory', loaded: LOADED.memory, select: () => screen.getByText('Runbook'), ready: 'Remove document' },
  { hash: '#/notes', loaded: LOADED.notes, select: () => screen.getByText('Buy a keyboard'), ready: 'Promote to memory' },
  { hash: '#/graph', loaded: LOADED.graph, select: () => screen.getByText('search_match'), ready: 'Promote' },
];

async function opened({ hash, loaded, select }: (typeof OPENED)[number]): Promise<Harness> {
  const it = await live(everything(), hash, { pane: 'open' });
  await loaded();
  if (select !== undefined) await it.user.click(select());
  await tick();
  return it;
}

describe('no write is offered while offline', () => {
  it.each(OPENED)('$hash', async (each) => {
    const it = await opened(each);
    const both = () => [...usable(main()), ...(screen.queryByRole('complementary') === null ? [] : usable(pane()))];
    // The control is there and works while live, or this proves nothing.
    expect(both().some((name) => name.startsWith(each.ready))).toBe(true);
    const letters = [...document.querySelectorAll('[data-pane-key]')].map((each) => each.getAttribute('data-pane-key')!);
    await cutOff(it);
    expect(both().filter((name) => WRITES.test(name))).toEqual([]);
    it.transport.clearCalls();
    // Nor by the keys the controls go by, nor by sending a form that has no button now.
    for (const letter of letters) await it.user.keyboard(letter);
    for (const form of document.querySelectorAll('main form, aside form')) fireEvent.submit(form);
    await tick();
    expect(it.transport.calls).toEqual([]);
    expect(within(document.body).queryAllByRole('checkbox', { name: /Prices match/ }).filter((each) => !each.matches(':disabled'))).toEqual([]);
    await bringBack(it);
    await waitFor(() => expect(both().some((name) => name.startsWith(each.ready))).toBe(true));
    await it.controller.stop();
  });
});

describe('the documents of Memory (D357)', () => {
  const CONTROLS = ['Add document', 'Import files', 'Refresh from files', 'Edit', 'Refresh from its file', 'Remove document'];

  it('are not added, imported, read again, edited or removed while offline', async () => {
    const it = await opened(OPENED.find(({ hash }) => hash === '#/memory')!);
    const control = (name: string) => screen.getByRole('button', { name });
    for (const name of CONTROLS) expect(control(name)).toBeEnabled();
    await cutOff(it);
    for (const name of CONTROLS) expect(control(name)).toBeDisabled();
    await it.controller.stop();
  });

  it('keep an edit and a folder that were half typed, and take them once the daemon is back', async () => {
    const { script } = memoryDaemon(RUNBOOK, { 'memory.import': { imported: 1, replaced: 0, unchanged: 0, docs: [], replaced_docs: [] } });
    const it = await openDoc(script);
    await it.user.click(screen.getByRole('button', { name: 'Import files' }));
    await it.user.type(screen.getByLabelText('Folder or .md file'), 'C:/notes');
    await it.user.click(inPane().getByRole('button', { name: 'Edit' }));
    await it.user.type(inPane().getByLabelText('Title'), ' mine');
    await cutOff(it);
    const [save, take] = [inPane().getByRole('button', { name: 'Save' }), screen.getByRole('button', { name: 'Import' })];
    expect([save, take].filter((each) => !each.matches(':disabled'))).toEqual([]);
    await it.user.keyboard('{Control>}{Enter}{/Control}');
    for (const form of document.querySelectorAll('form')) fireEvent.submit(form);
    await tick();
    expect([...sentTo(it, 'memory.update'), ...sentTo(it, 'memory.import')]).toEqual([]);

    await bringBack(it);
    expect(screen.getByLabelText('Folder or .md file')).toHaveValue('C:/notes');
    expect(inPane().getByLabelText('Title')).toHaveValue('Runbook mine');
    await it.user.click(screen.getByRole('button', { name: 'Import' }));
    await waitFor(() => expect(sentTo(it, 'memory.import')).toEqual([{ path: 'C:/notes' }]));
    await it.user.click(inPane().getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(sentTo(it, 'memory.update')).toEqual([{ id: 'd1', title: 'Runbook mine', expected_rev: 4 }]));
    await it.controller.stop();
  });

  it('are not said to be read while offline, as that lets the edit go', async () => {
    const { script, server } = memoryDaemon();
    const it = await openDoc(script);
    await it.user.click(inPane().getByRole('button', { name: 'Edit' }));
    await it.user.type(inPane().getByLabelText('Title'), ' mine');
    await changeElsewhere(it, server, { body: 'Step zero.' });
    const read = await inPane().findByRole('button', { name: 'I have read it' });
    expect(read).toBeEnabled();
    await cutOff(it);
    expect(read).toBeDisabled();
    await it.controller.stop();
  });
});

describe('what was being typed', () => {
  it.each([
    { hash: '#/notes', loaded: LOADED.notes, method: 'note.add', open: null, field: 'Capture', text: 'half a thought', answer: noteRow({ short_id: 9 }) },
    { hash: '#/tasks', loaded: LOADED.tasks, method: 'task.add', open: 'New task', field: 'Title', text: 'half a title', answer: { id: 'uuid-2', short_id: 2, title: 'half a title', project: null } },
    { hash: '#/projects', loaded: LOADED.projects, method: 'project.create', open: 'New project', field: 'Name', text: 'website2', answer: { name: 'website2', default: false, current_default: null } },
  ])('stays through an outage on $hash, is refused meanwhile, and is saved after it', async ({ hash, loaded, method, open, field, text, answer }) => {
    const it = await live(everything({ [method]: answer }), hash);
    await loaded();
    if (open !== null) await it.user.click(await screen.findByRole('button', { name: open }));
    const input = () => within(main()).getByLabelText(field, { selector: 'input' });
    await it.user.type(input(), text);
    await cutOff(it);
    expect(input()).toHaveValue(text);

    // Enter in the field, and a submit that no button guards.
    fireEvent.submit(input().closest('form')!);
    await tick();
    expect(it.transport.countOf(method)).toBe(0);
    expect(input()).toHaveValue(text);
    // Refused before it was sent is no change to go and check.
    expect(screen.queryByText(/got no answer/)).toBeNull();

    await bringBack(it);
    expect(input()).toHaveValue(text);
    fireEvent.submit(input().closest('form')!);
    await waitFor(() => expect(it.transport.countOf(method)).toBe(1));
    await it.controller.stop();
    cleanup();
  });
});

describe('what a screen reader hears of it', () => {
  it('one line when the connection goes, one when it is back, and none in between', async () => {
    const it = await live(everything(), '#/tasks');
    await LOADED.tasks();
    const line = screen.getByTestId('connection-news');
    expect(line).toHaveAttribute('role', 'status');
    expect(line).toBeEmptyDOMElement();
    const heard: string[] = [];
    const watch = new MutationObserver(() => void heard.push(line.textContent));
    watch.observe(line, { childList: true, characterData: true, subtree: true });

    await cutOff(it);
    // Several tries and ticks of the countdown, and another screen without a copy.
    await act(async () => void (await it.controller.retryNow()));
    await act(async () => void (await new Promise((done) => setTimeout(done, 2200))));
    await visit('#/notes');
    expect(within(notice()).queryByRole('status')).toBeNull();
    expect(heard).toEqual([expect.stringMatching(/^Offline since \d\d:\d\d\. Changes are paused\. Retrying automatically\.$/)]);

    await bringBack(it);
    await tick();
    expect(heard.slice(1)).toEqual(['Back online. Changes can be saved again.']);
    watch.disconnect();
    await it.controller.stop();
  }, 10_000);
});
