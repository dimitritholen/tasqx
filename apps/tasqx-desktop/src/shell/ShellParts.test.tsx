import { render, screen, within } from '@testing-library/react';

import { taskRow } from '../test/scripted';
import type { Cards } from '../state/store';
import { RunningCard, TasksSummary } from './ShellParts';

const START = new Date(Date.now() - 12 * 60_000).toISOString();

test('names each running task on the page with its own Stop', () => {
  const onStop = vi.fn();
  render(
    <RunningCard
      running={[taskRow({ short_id: 55, title: 'Ship it', status: 'active', active_since: START })]}
      active={1}
      now={Date.now()}
      stands={false}
      writable
      onStop={onStop}
    />,
  );
  const card = screen.getByRole('region', { name: 'Running, 1' });
  expect(within(card).getByRole('link', { name: '#55Ship it' })).toHaveAttribute('href', '#/tasks?sel=55');
  within(card).getByRole('button', { name: 'Stop #55' }).click();
  expect(onStop).toHaveBeenCalledWith(expect.objectContaining({ id: 'uuid-55' }));
});

test('a timer that cannot be named is counted and linked, never shown as "more" with nothing above it', () => {
  render(<RunningCard running={[]} active={1} now={Date.now()} stands={false} writable onStop={vi.fn()} />);
  const card = screen.getByRole('region', { name: 'Running, 1' });
  expect(within(card).getByRole('link', { name: 'Show the running task' })).toHaveAttribute('href', '#/tasks?filter=status%3Aactive');
  expect(card).not.toHaveTextContent('more running');
});

test('when the time stands still the card says when it last saw the timer, and offers no Stop', () => {
  const seen = new Date();
  seen.setHours(16, 42, 0, 0);
  render(
    <RunningCard
      running={[taskRow({ short_id: 55, status: 'active', active_since: START })]}
      active={1}
      now={seen.getTime()}
      stands
      writable
      onStop={vi.fn()}
    />,
  );
  expect(screen.getByText('Last seen 16:42')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Stop #55' })).toBeDisabled();
});

test('a read that failed has no task count: not a 0, and not the total of the list before it', () => {
  const cards = { overdue: 1, active: 1 } as Cards;
  const summary = (total: number, failed: boolean) => <TasksSummary filter="statuz:open" total={total} loading={false} failed={failed} cards={cards} />;
  const { container, rerender } = render(summary(0, true));
  expect(container).toHaveTextContent(/^Custom view1 overdue▶ 1 running$/);
  rerender(summary(312, true));
  expect(container).not.toHaveTextContent(/tasks?\b/);
  rerender(summary(0, false));
  expect(container).toHaveTextContent('0 tasks');
});
