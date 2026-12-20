import { render, screen, within } from '@testing-library/react';

import { taskRow } from '../test/scripted';
import { RunningCard } from './ShellParts';

const START = new Date(Date.now() - 12 * 60_000).toISOString();

test('names each running task on the page with its own Stop', () => {
  const onStop = vi.fn();
  render(
    <RunningCard
      rows={[taskRow({ short_id: 55, title: 'Ship it', status: 'active', active_since: START })]}
      active={1}
      writable
      offlineSince={null}
      onStop={onStop}
    />,
  );
  const card = screen.getByRole('region', { name: 'Running, 1' });
  expect(within(card).getByRole('link', { name: '#55Ship it' })).toHaveAttribute('href', '#/tasks?sel=55');
  within(card).getByRole('button', { name: 'Stop #55' }).click();
  expect(onStop).toHaveBeenCalledWith(55);
});

test('a timer off the loaded page is counted and linked, never shown as "more" with nothing above it', () => {
  render(<RunningCard rows={[]} active={1} writable offlineSince={null} onStop={vi.fn()} />);
  const card = screen.getByRole('region', { name: 'Running, 1' });
  expect(within(card).getByRole('link', { name: 'Show the running task' })).toHaveAttribute('href', '#/tasks?filter=status%3Aactive');
  expect(card).not.toHaveTextContent('more running');
});

test('offline, the card says when it last saw the timer and its Stop is disabled', () => {
  const seen = new Date();
  seen.setHours(16, 42, 0, 0);
  render(
    <RunningCard
      rows={[taskRow({ short_id: 55, status: 'active', active_since: START })]}
      active={1}
      writable={false}
      offlineSince={seen.getTime()}
      onStop={vi.fn()}
    />,
  );
  expect(screen.getByText('Last seen 16:42')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Stop #55' })).toBeDisabled();
});
