import { act, screen, waitFor, within } from '@testing-library/react';

import { REFRESH_DEBOUNCE_MS } from '../state/debounce';
import { event, PAGE, panel, tail } from '../test/dashboard';
import { baselineScript, live } from '../test/harness';
import type { Harness } from '../test/harness';
import { fails, taskDetail } from '../test/scripted';
import type { Script } from '../test/scripted';

/** A row in Activity opens the task it names, by its uuid (task 210). */

const DONE = event('e2', 'done', { short_id: 60 });
const TASK = taskDetail({ short_id: 60, id: DONE.entity_id, title: 'Renew the certificate', status: 'done' });
const activity = () => within(panel('Activity'));
const pane = () => screen.findByRole('complementary', { name: 'Inspector' });
const asked = (it: Harness) => it.transport.calls.filter((call) => call.method === 'task.get').map((call) => call.params['ref']);

/** `get` answers for the task, by whatever it is asked with. */
const having = (events = [DONE], get: Script[string] = TASK) => live(baselineScript(PAGE, { 'event.list': tail(events), 'task.get': get }));

describe('the task in an Activity row', () => {
  it('opens in the pane by click, looked up by its uuid', async () => {
    const it = await having();
    await it.user.click(await activity().findByRole('button', { name: 'Open #60' }));
    expect(within(await pane()).getByRole('heading', { name: 'Renew the certificate' })).toBeInTheDocument();
    expect(asked(it)[0]).toBe(DONE.entity_id);
    expect(window.location.hash).toBe('#/dashboard?sel=60');
  });

  it('opens by Enter, and Esc gives focus back to the row', async () => {
    const it = await having();
    const link = await activity().findByRole('button', { name: 'Open #60' });
    link.focus();
    await it.user.keyboard('{Enter}');
    await pane();
    await it.user.keyboard('{Escape}');
    expect(screen.queryByRole('complementary', { name: 'Inspector' })).toBeNull();
    expect(link).toHaveFocus();
  });

  it('opens under the number it has now, not the one the event was written with', async () => {
    const it = await having([DONE], (params: Record<string, unknown>) =>
      params['ref'] === 60 ? taskDetail({ short_id: 60, title: 'Another task' }) : { ...TASK, short_id: 71 });
    await it.user.click(await activity().findByRole('button', { name: 'Open #60' }));
    expect(within(await pane()).getByRole('heading', { name: 'Renew the certificate' })).toBeInTheDocument();
    expect(window.location.hash).toBe('#/dashboard?sel=71');
  });

  it('is a link for each task of a run of imports', async () => {
    const it = await having([event('i1', 'import', { short_id: 61 }), event('i2', 'import', { short_id: 60 })]);
    await it.user.click(await activity().findByText('Imported 2 tasks'));
    expect(activity().getAllByRole('button').map((link) => link.textContent)).toEqual(['#61', '#60']);
  });

  it('is no link for a note, a project or a task that could not be read', async () => {
    const note = { ...event('n1', 'note.add', { short_id: 6 }), entity: 'note' };
    await having([note, event('e7', 'done', null)], fails('internal', 'busy'));
    await waitFor(() => expect(panel('Activity')).toHaveTextContent('its number could not be read'));
    expect(activity().queryByRole('button')).toBeNull();
  });

  // Undoing the completion of a repeating task deletes the next one, whose own event had its number.
  it('is no link once an undo took the task away, and the row says so', async () => {
    const spawned = event('e3', 'add', { short_id: 61 });
    const undo = event('e4', 'undo', { short_id: 60 });
    await having([undo, spawned], (params: Record<string, unknown>) =>
      params['ref'] === spawned.entity_id ? fails('not_found', 'no such task') : { ...TASK, id: undo.entity_id });
    await waitFor(() => expect(panel('Activity')).toHaveTextContent('Added a removed task'));
    expect(activity().queryByRole('button', { name: 'Open #61' })).toBeNull();
    expect(activity().getByRole('button', { name: 'Open #60' })).toBeInTheDocument();
  });

  it('that turns out to be gone at the press says so, loses its link and keeps the focus in the row', async () => {
    const it = await having([DONE], fails('not_found', 'no such task'));
    await it.user.click(await activity().findByRole('button', { name: 'Open #60' }));
    await waitFor(() => expect(panel('Activity')).toHaveTextContent('Done a removed task'));
    expect(activity().queryByRole('button')).toBeNull();
    expect(activity().getByRole('listitem')).toContainElement(document.activeElement as HTMLElement);
    expect(window.location.hash).toBe('#/dashboard');
  });

  it('that could not be opened keeps its link and says why', async () => {
    const it = await having([DONE], fails('internal', 'busy'));
    await it.user.click(await activity().findByRole('button', { name: 'Open #60' }));
    expect(await activity().findByRole('status')).toHaveTextContent('#60 could not be opened. internal busy');
    expect(activity().getByRole('button', { name: 'Open #60' })).toHaveFocus();
  });

  it('answers only the last press', async () => {
    const first = event('e1', 'done', { short_id: 50 });
    let slow: (value: unknown) => void = () => {};
    const it = await having([DONE, first], (params: Record<string, unknown>) =>
      params['ref'] === first.entity_id ? new Promise((done) => (slow = done)) : TASK);
    await it.user.click(await activity().findByRole('button', { name: 'Open #50' }));
    await it.user.click(activity().getByRole('button', { name: 'Open #60' }));
    await waitFor(() => expect(window.location.hash).toBe('#/dashboard?sel=60'));
    await act(async () => slow({ ...TASK, id: first.entity_id, short_id: 50 }));
    expect(window.location.hash).toBe('#/dashboard?sel=60');
  });

  it('opens the very task that was found, whatever its number is by then', async () => {
    const it = await having([DONE], (params: Record<string, unknown>) =>
      params['ref'] === 60 ? taskDetail({ short_id: 60, id: 'uuid-other', title: 'Another task' }) : TASK);
    await it.user.click(await activity().findByRole('button', { name: 'Open #60' }));
    expect(within(await pane()).getByRole('heading', { name: 'Renew the certificate' })).toBeInTheDocument();
    await act(async () => void (await new Promise((done) => setTimeout(done, 0))));
    expect(within(await pane()).getByRole('heading', { name: 'Renew the certificate' })).toBeInTheDocument();
    expect(asked(it)).not.toContain(60);
  });

  it('opens nothing once another task was selected meanwhile', async () => {
    let slow: (value: unknown) => void = () => {};
    const it = await having([DONE], (params: Record<string, unknown>) =>
      params['ref'] === DONE.entity_id ? new Promise((done) => (slow = done)) : taskDetail({ short_id: 1 }));
    await it.user.click(await activity().findByRole('button', { name: 'Open #60' }));
    await act(async () => void (window.location.hash = '#/dashboard?sel=1'));
    await waitFor(() => expect(it.store.getState().route.sel).toBe(1));
    await act(async () => slow(TASK));
    expect(window.location.hash).toBe('#/dashboard?sel=1');
    expect(it.store.getState().route.sel).toBe(1);
  });

  it('stays a link through a refresh that is not about it', async () => {
    const it = await having();
    const link = await activity().findByRole('button', { name: 'Open #60' });
    link.focus();
    await act(async () => {
      it.transport.pushEvent({ entity: 'task', op: 'annotation.add', short_id: 1, _rev: 9 });
      await new Promise((done) => setTimeout(done, REFRESH_DEBOUNCE_MS + 100));
    });
    expect(link).toHaveFocus();
  });
});
