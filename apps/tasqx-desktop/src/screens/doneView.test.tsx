import { act, fireEvent, screen, waitFor } from '@testing-library/react';

import { doneFilter } from '../state/days';
import { baselineScript, live } from '../test/harness';
import { taskList, taskRow } from '../test/scripted';

describe('the Done view moves with the days (D328)', () => {
  const NIGHT = new Date(2026, 11, 21, 23, 59, 30);
  const picker = () => screen.getByRole('combobox', { name: 'Saved view' });
  beforeEach(() => vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'], now: NIGHT }));
  afterEach(() => vi.useRealTimers());
  const pastMidnight = async () => {
    await act(async () => void vi.advanceTimersByTime(61_000));
    await act(async () => undefined);
  };

  /** Opens the view from its tile, as a user would. */
  async function opened() {
    const it = await live(baselineScript(taskList([taskRow({ short_id: 1 })])), '#/dashboard');
    fireEvent.click(screen.getByRole('button', { name: /Done, last 7 days$/ }));
    await waitFor(() => expect(picker()).toHaveDisplayValue('Done, last 7 days'));
    return it;
  }

  it('while it is open', async () => {
    const it = await opened();
    const before = it.store.getRoute().filter;
    await pastMidnight();
    expect(it.store.getRoute().filter).toBe(doneFilter());
    expect(it.store.getRoute().filter).not.toBe(before);
    expect(picker()).toHaveDisplayValue('Done, last 7 days');
  });

  it('and when its address is opened again the next day', async () => {
    const it = await opened();
    const address = window.location.hash;
    window.location.hash = '#/notes';
    await screen.findByRole('heading', { name: 'Notes', level: 1 });
    await pastMidnight();
    window.location.hash = address;
    await waitFor(() => expect(picker()).toHaveDisplayValue('Done, last 7 days'));
    expect(it.store.getRoute().filter).toBe(doneFilter());
  });

  it('until another filter is typed', async () => {
    await opened();
    const field = screen.getByRole('textbox', { name: 'Filter' });
    fireEvent.change(field, { target: { value: 'status:done' } });
    fireEvent.keyDown(field, { key: 'Enter' });
    await waitFor(() => expect(picker()).toHaveDisplayValue('Custom'));
    expect(window.location.hash).toBe('#/tasks?filter=status%3Adone');
  });
});
