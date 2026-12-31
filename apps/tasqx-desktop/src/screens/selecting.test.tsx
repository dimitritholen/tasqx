import { act, fireEvent, screen } from '@testing-library/react';

import { bulks, click, count, inPane, keys, many, pane, pause, readsOfAll, row, selected, selecting } from '../test/selecting';
import { taskRow } from '../test/scripted';

/** Which tasks are selected, by mouse and by keys, and what happens to them when the list changes (D397). */

afterEach(() => vi.restoreAllMocks());

describe('choosing', () => {
  it('Ctrl+click starts from the open row, and takes a row out again', async () => {
    const { it } = await selecting(many(5));
    expect(count()).toBe('');
    await click(it, 3, 'Control');
    expect(selected()).toEqual([1, 3]);
    expect(count()).toBe('2 selected');
    // The open row is another thing than a selected one.
    expect(row(1)).toHaveAttribute('aria-current', 'true');
    expect(row(3)).not.toHaveAttribute('aria-current');
    expect(window.location.hash).toContain('sel=1');
    await click(it, 4, 'Control');
    await click(it, 1, 'Control');
    expect(selected()).toEqual([3, 4]);
    // One that is left is the open task, as after a click on it.
    await click(it, 3, 'Control');
    expect(selected()).toEqual([4]);
    expect(window.location.hash).toContain('sel=4');
    expect(count()).toBe('');
  });

  it('a plain click, an arrow and j go back to one task', async () => {
    const { it } = await selecting(many(5));
    for (const back of [() => click(it, 1), () => keys(it, '{ArrowUp}'), () => keys(it, 'k')]) {
      await click(it, 2, 'Control');
      expect(count()).toBe('2 selected');
      await back();
      expect(selected()).toEqual([1]);
      expect(count()).toBe('');
    }
  });

  it('Shift+click selects from the last chosen row, in the order shown, and keeps what Ctrl chose', async () => {
    const { it } = await selecting([5, 3, 1, 4, 2, 6].map((id) => taskRow({ short_id: id })), '#/tasks?sel=5');
    await click(it, 4, 'Control');
    await click(it, 6, 'Shift');
    expect(selected()).toEqual([5, 4, 2, 6]);
    await click(it, 1, 'Shift');
    expect(selected()).toEqual([5, 1, 4]);
  });

  it('the keyboard does the same without a mouse', async () => {
    const { it } = await selecting(many(6));
    act(() => row(1).focus());
    await keys(it, '{Shift>}{ArrowDown}{ArrowDown}{ArrowDown}{ArrowUp}{/Shift}');
    expect(selected()).toEqual([1, 2, 3]);
    expect(row(3)).toHaveFocus();
    await keys(it, '{Control>}{ArrowDown}{ArrowDown}{/Control}');
    expect(selected()).toEqual([1, 2, 3]);
    expect(row(5)).toHaveFocus();
    await keys(it, ' ');
    expect(selected()).toEqual([1, 2, 3, 5]);
    await keys(it, '{Shift>}J{/Shift}');
    expect(selected()).toEqual([1, 2, 3, 5, 6]);
  });

  it('on macOS only Cmd counts: Ctrl+click is the right click there', async () => {
    vi.spyOn(navigator, 'platform', 'get').mockReturnValue('MacIntel');
    const { it } = await selecting(many(3));
    await click(it, 2, 'Control');
    expect(selected()).toEqual([1]);
    await click(it, 2, 'Meta');
    expect(selected()).toEqual([1, 2]);
  });

  it('a choice right after a click counts, though the address follows the click later', async () => {
    const { it } = await selecting(many(5));
    fireEvent.click(row(2));
    fireEvent.click(row(4), { ctrlKey: true });
    await pause();
    expect(selected()).toEqual([2, 4]);
    fireEvent.click(row(3));
    fireEvent.keyDown(row(3), { key: 'a', ctrlKey: true });
    await pause();
    expect(count()).toBe('All 5 selected');
    // Another task opened from elsewhere does end it.
    act(() => void (window.location.hash = '#/tasks?sel=5'));
    await pause();
    expect(selected()).toEqual([5]);
    expect(it.transport.countOf('task.bulk')).toBe(0);
  });

  it('the grid says that several can be selected, and the dashboard has no such list', async () => {
    const { it } = await selecting(many(3));
    expect(screen.getByRole('grid', { name: 'Tasks' })).toHaveAttribute('aria-multiselectable', 'true');
    await click(it, 2, 'Control');
    act(() => void (window.location.hash = '#/dashboard'));
    await pause();
    expect(await screen.findByRole('grid', { name: 'Working set' })).not.toHaveAttribute('aria-multiselectable');
    act(() => void (window.location.hash = '#/tasks?sel=1'));
    await pause();
    expect(selected()).toEqual([1]);
  });
});

describe('Ctrl+A', () => {
  it('takes what the filter gives over all pages, and says how many', async () => {
    const { it } = await selecting(many(120));
    await keys(it, '{Control>}a{/Control}');
    expect(count()).toBe('All 120 selected');
    expect(selected()).toHaveLength(50);
    await keys(it, ']');
    expect(selected()).toHaveLength(50);
    expect(count()).toBe('All 120 selected');
  });

  it('refuses in words what is more than one call takes, and selects no part of it', async () => {
    const { it, server } = await selecting(many(3));
    server.rows = many(10_001);
    await keys(it, '{Control>}a{/Control}');
    expect(count()).toBe('');
    expect(selected()).toEqual([1]);
    expect(screen.getByText('This filter gives 10,001 tasks, and at most 10,000 can be selected at once. Nothing was selected.')).toBeVisible();
  });

  it('selects the text in a text field, and no tasks', async () => {
    const { it } = await selecting(many(3));
    await it.user.click(screen.getByLabelText('Filter'));
    await keys(it, '{Control>}a{/Control}');
    expect(count()).toBe('');
    expect(readsOfAll(it)).toEqual([]);
  });

  it('that is overtaken by a click selects nothing', async () => {
    const { it } = await selecting(many(3));
    const list = it.transport.script['task.list'] as (params: Record<string, unknown>) => unknown;
    it.transport.script['task.list'] = async (params: Record<string, unknown>) => {
      await new Promise((done) => setTimeout(done, 40));
      return list(params);
    };
    await it.user.keyboard('{Control>}a{/Control}');
    await click(it, 2);
    await pause(80);
    expect(selected()).toEqual([2]);
  });
});

describe('Escape', () => {
  it('clears the selection before it closes the pane or clears the filter', async () => {
    const { it } = await selecting(many(3), '#/tasks?filter=all&sel=1');
    await click(it, 2, 'Control');
    await it.user.click(screen.getByRole('button', { name: 'Change the 2 selected tasks' }));
    act(() => row(2).focus());
    await keys(it, '{Escape}');
    expect(count()).toBe('');
    expect(row(2)).toHaveFocus();
    expect(pane()).toBeVisible();
    expect(window.location.hash).toContain('filter=all');
  });

  it('with the pane closed does so from anywhere on the screen', async () => {
    const { it } = await selecting(many(3), '#/tasks?filter=all&sel=1');
    await click(it, 2, 'Control');
    act(() => (document.activeElement as HTMLElement).blur());
    await keys(it, '{Escape}');
    expect(count()).toBe('');
    expect(window.location.hash).toContain('filter=all');
  });
});

describe('when the list changes', () => {
  const tagged = () => many(6).map((each) => ({ ...each, tags: each.short_id % 2 === 0 ? ['web'] : [] }));

  it('a task that leaves the list leaves the selection, and the reader keeps the focus and the rest', async () => {
    const { it, server } = await selecting(many(5));
    await click(it, 2, 'Control');
    await click(it, 3, 'Control');
    act(() => row(3).focus());
    server.rows = server.rows.filter((each) => each.short_id !== 2);
    act(() => it.transport.pushEvent({ op: 'done', entity: 'task', entity_id: 'uuid-2', short_id: 2, _rev: 2 }));
    await pause(400);
    expect(selected()).toEqual([1, 3]);
    expect(count()).toBe('2 selected');
    expect(row(3)).toHaveFocus();
  });

  it('a burst of events is one read of the list', async () => {
    const { it } = await selecting(many(5));
    await click(it, 2, 'Control');
    it.transport.clearCalls();
    act(() => {
      for (let n = 0; n < 200; n += 1) it.transport.pushEvent({ op: 'modify', entity: 'task', entity_id: 'uuid-2', short_id: 2, _rev: n + 2 });
    });
    await pause(400);
    expect(readsOfAll(it)).toHaveLength(1);
  });

  it('another filter keeps what is in it too; another page or order keeps all', async () => {
    const { it } = await selecting(tagged(), '#/tasks?filter=all&sel=2');
    await click(it, 3, 'Control');
    await click(it, 4, 'Control');
    act(() => void (window.location.hash = '#/tasks?filter=all&sel=2&sort=due'));
    await pause();
    expect(count()).toBe('3 selected');
    act(() => void (window.location.hash = '#/tasks?filter=%2Bweb&sel=2'));
    await pause();
    expect(selected()).toEqual([2, 4]);
    expect(count()).toBe('2 selected');
  });

  it('the one that is left is the open task', async () => {
    const { it, server } = await selecting(many(3));
    await click(it, 2, 'Control');
    server.rows = server.rows.slice(1);
    act(() => it.transport.pushEvent({ op: 'done', entity: 'task', entity_id: 'uuid-1', short_id: 1, _rev: 2 }));
    await pause(400);
    expect(selected()).toEqual([2]);
    expect(count()).toBe('');
    expect(window.location.hash).toContain('sel=2');
  });

  it('nothing is read while a question over the selection is open', async () => {
    const { it } = await selecting(many(3));
    await click(it, 2, 'Control');
    await keys(it, 'd');
    expect(bulks(it, true)).toHaveLength(1);
    it.transport.clearCalls();
    act(() => it.transport.pushEvent({ op: 'modify', entity: 'task', entity_id: 'uuid-2', short_id: 2, _rev: 2 }));
    await pause(400);
    expect(readsOfAll(it)).toEqual([]);
    await it.user.click(inPane('Keep them'));
    await pause();
    expect(readsOfAll(it)).toHaveLength(1);
  });
});
