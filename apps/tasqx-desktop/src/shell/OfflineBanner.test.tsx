import { cleanup, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ComponentProps } from 'react';

import { clock } from '../state/due';
import { ConnectionNews } from './ConnectionNews';
import { OfflineBanner, offlineKind } from './OfflineBanner';

type Props = ComponentProps<typeof OfflineBanner>;

function banner(overrides: Partial<Props> = {}) {
  const props: Props = {
    kind: 'warm',
    snapshotAt: null,
    offlineSince: new Date('2026-09-19T14:05:00Z').getTime(),
    nextRetryAt: Date.now() + 8000,
    attempt: 3,
    noDaemonAt: null,
    diagnostic: null,
    stopped: false,
    onStop: vi.fn(),
    onRetryNow: vi.fn(),
    connectionHref: '#/settings',
    ...overrides,
  };
  render(<OfflineBanner {...props} />);
  return props;
}

test('the four states follow from the connection and whether a copy is on screen (D307)', () => {
  expect(offlineKind({ offline: false, stopped: false, status: 'live' }, true)).toBeNull();
  expect(offlineKind({ offline: true, stopped: false, status: 'disconnected' }, true)).toBe('warm');
  expect(offlineKind({ offline: true, stopped: false, status: 'disconnected' }, false)).toBe('cold');
  expect(offlineKind({ offline: true, stopped: false, status: 'synchronizing' }, true)).toBe('reconnecting');
  expect(offlineKind({ offline: true, stopped: true, status: 'disconnected' }, true)).toBe('stopped');
  expect(offlineKind({ offline: true, stopped: true, status: 'disconnected' }, false)).toBe('cold');
});

test('warm offline is a labelled region with the time of the copy, and neither an alert nor a live region', () => {
  const read = Date.now();
  banner({ snapshotAt: read });
  const region = screen.getByRole('region', { name: 'Offline' });
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  expect(within(region).queryByRole('status')).not.toBeInTheDocument();
  expect(region).toHaveTextContent(`Showing what this screen last read, snapshot ${clock(read)}. You can read what is here; changes are paused, and new filters wait, until the daemon answers.`);
  expect(region).toHaveTextContent(/Next try in \d+ s\./);
});

test('a screen that shows nothing it read claims no copy', () => {
  banner();
  expect(screen.getByRole('region', { name: 'Offline' })).not.toHaveTextContent(/snapshot|last read/);
});

test('the news is the outage, its stop and its end, and nothing before the first one', () => {
  const at = new Date(2026, 8, 19, 14, 5).getTime();
  const { rerender } = render(<ConnectionNews state={{ offline: false, offlineSince: null, stopped: false }} />);
  const line = screen.getByRole('status');
  expect(line).toBeEmptyDOMElement();
  const say = (offline: boolean, stopped = false) => {
    rerender(<ConnectionNews state={{ offline, stopped, offlineSince: offline ? at : null }} />);
    return line.textContent;
  };
  expect(say(true)).toBe('Offline since 14:05. Changes are paused. Retrying automatically.');
  expect(say(true, true)).toBe('Offline, not retrying. Press r to try again.');
  expect(say(false)).toBe('Back online. Changes can be saved again.');
});

test('while retrying, Retry now (r) and Stop call back (D160 keeps Stop)', async () => {
  const user = userEvent.setup();
  const props = banner();
  const retry = screen.getByRole('button', { name: 'Retry now' });
  expect(retry).toHaveAttribute('aria-keyshortcuts', 'r');
  await user.click(retry);
  await user.click(screen.getByRole('button', { name: 'Stop' }));
  expect(props.onRetryNow).toHaveBeenCalledTimes(1);
  expect(props.onStop).toHaveBeenCalledTimes(1);
});

test('stopped says nothing retries and offers Try again, without a Stop', async () => {
  const user = userEvent.setup();
  const props = banner({ kind: 'stopped', nextRetryAt: null });
  const region = screen.getByRole('region', { name: 'Offline' });
  expect(region).toHaveTextContent('Offline, not retrying.');
  expect(screen.queryByRole('button', { name: 'Stop' })).not.toBeInTheDocument();
  await user.click(screen.getByRole('button', { name: 'Try again' }));
  expect(props.onRetryNow).toHaveBeenCalledTimes(1);
});

test('reconnecting is its own region and says the list is still the earlier copy', () => {
  banner({ kind: 'reconnecting', nextRetryAt: null, snapshotAt: Date.now() });
  const region = screen.getByRole('region', { name: 'Reconnecting' });
  expect(region).toHaveTextContent(/The list below is still the earlier copy, snapshot \d\d:\d\d\./);
});

test('cold offline shows no data, only what to do and where the address is set', () => {
  banner({ kind: 'cold', offlineSince: null });
  const region = screen.getByRole('region', { name: 'Offline' });
  expect(within(region).getByRole('heading', { name: 'Can’t reach the daemon yet' })).toBeInTheDocument();
  expect(within(region).getByRole('link', { name: 'Connection settings' })).toHaveAttribute('href', '#/settings');
  expect(within(region).getByRole('button', { name: 'Retry now' })).toBeInTheDocument();
  expect(within(region).getByRole('button', { name: 'Stop' })).toBeInTheDocument();
});

test('the cold state says the next try, the attempt and what works offline as lines of their own', () => {
  banner({ kind: 'cold', offlineSince: null });
  const lines = () => [...screen.getByText('Appearance and Updates in Settings work offline.').parentElement!.children].map((line) => line.textContent);
  expect(lines()).toEqual([expect.stringMatching(/^Next try in \d+ s\.$/), 'Attempt 3.', 'Appearance and Updates in Settings work offline.']);
});

test('the cold state keeps its lines in place while a try is out, and names no try once stopped', () => {
  banner({ kind: 'cold', offlineSince: null, nextRetryAt: null });
  expect(screen.getByText('Trying now.')).toBeInTheDocument();
  cleanup();
  banner({ kind: 'cold', offlineSince: null, nextRetryAt: null, stopped: true });
  expect(screen.getByText('Appearance and Updates in Settings work offline.')).toBeInTheDocument();
  expect(screen.queryByText(/Trying now|Attempt/)).not.toBeInTheDocument();
});

// Task 100 / D303: the owner saw only "Offline — retrying (attempt 7)" while no
// daemon was running at all. The notice says what is wrong and what to run.
test.each(['warm', 'cold', 'stopped'] as const)('%s, with no daemon on the address, names it and the command that starts one', (kind) => {
  banner({ kind, attempt: 7, noDaemonAt: 'tasqx-default', diagnostic: 'connect failed: no tasqx daemon at tasqx-default' });
  expect(screen.getByRole('region', { name: 'Offline' })).toHaveTextContent(
    'No tasqx daemon is running at tasqx-default. Start one on that address in a terminal with tasqx daemon --socket tasqx-default; the app connects as soon as it is up.',
  );
  // The address goes into the command: a bare `tasqx daemon` binds wherever that
  // terminal's TASQX_SOCK points, which need not be where the app is looking.
  expect(screen.getByText('tasqx daemon --socket tasqx-default', { selector: 'code' })).toBeInTheDocument();
});

test('any other failure shows its reason and where to look next', () => {
  banner({ diagnostic: 'connect failed: Access is denied. (os error 5)' });
  expect(screen.getByRole('region', { name: 'Offline' })).toHaveTextContent(
    'Cannot reach the tasqx daemon: connect failed: Access is denied. (os error 5). Settings › Connection shows the address the app uses; it has to match the one tasqx daemon listens on.',
  );
});
