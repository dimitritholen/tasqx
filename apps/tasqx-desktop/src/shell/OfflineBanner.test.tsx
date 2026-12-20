import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

import { OfflineBanner } from './OfflineBanner';

test('the banner alerts with the next retry time and the attempt count', () => {
  const at = new Date('2026-09-19T14:05:09Z').getTime();
  render(<OfflineBanner nextRetryAt={at} attempt={3} noDaemonAt={null} diagnostic={null} onStop={vi.fn()} onRetryNow={vi.fn()} />);
  const alert = screen.getByRole('alert');
  expect(alert).toHaveTextContent(`Offline — retrying at ${new Date(at).toLocaleTimeString('en')} (attempt 3)`);
});

test('without a scheduled retry it says retries are stopped', () => {
  render(<OfflineBanner nextRetryAt={null} attempt={4} noDaemonAt={null} diagnostic={null} onStop={vi.fn()} onRetryNow={vi.fn()} />);
  expect(screen.getByRole('alert')).toHaveTextContent('Offline — not retrying (attempt 4)');
});

test('a first connect still in flight says connecting, not stopped', () => {
  render(<OfflineBanner nextRetryAt={null} attempt={0} noDaemonAt={null} diagnostic={null} onStop={vi.fn()} onRetryNow={vi.fn()} />);
  expect(screen.getByRole('alert')).toHaveTextContent('Offline — connecting (attempt 0)');
});

test('Stop and Retry now call back', async () => {
  const onStop = vi.fn();
  const onRetryNow = vi.fn();
  const user = userEvent.setup();
  render(<OfflineBanner nextRetryAt={Date.now()} attempt={1} noDaemonAt={null} diagnostic={null} onStop={onStop} onRetryNow={onRetryNow} />);

  await user.click(screen.getByRole('button', { name: 'Stop' }));
  await user.click(screen.getByRole('button', { name: 'Retry now' }));
  expect(onStop).toHaveBeenCalledTimes(1);
  expect(onRetryNow).toHaveBeenCalledTimes(1);
});

// Task 100: the owner saw only "Offline — retrying (attempt 7)" while no daemon
// was running at all. The banner says what is wrong and what to run.
test('with no daemon on the address it names the address and the command that starts one', () => {
  render(
    <OfflineBanner
      nextRetryAt={Date.now()}
      attempt={7}
      noDaemonAt="tasqx-default"
      diagnostic="connect failed: no tasqx daemon at tasqx-default"
      onStop={vi.fn()}
      onRetryNow={vi.fn()}
    />,
  );
  const alert = screen.getByRole('alert');
  expect(alert).toHaveTextContent(/^Offline — retrying at .+ \(attempt 7\)/);
  expect(alert).toHaveTextContent(
    'No tasqx daemon is running at tasqx-default. Start one on that address in a terminal with tasqx daemon --socket tasqx-default; the app connects as soon as it is up.',
  );
  // The address goes into the command: a bare `tasqx daemon` binds wherever that
  // terminal's TASQX_SOCK points, which need not be where the app is looking.
  expect(screen.getByText('tasqx daemon --socket tasqx-default', { selector: 'code' })).toBeInTheDocument();
});

test('any other failure shows its reason and where to look next', () => {
  render(
    <OfflineBanner
      nextRetryAt={Date.now()}
      attempt={2}
      noDaemonAt={null}
      diagnostic="connect failed: Access is denied. (os error 5)"
      onStop={vi.fn()}
      onRetryNow={vi.fn()}
    />,
  );
  expect(screen.getByRole('alert')).toHaveTextContent(
    'Cannot reach the tasqx daemon: connect failed: Access is denied. (os error 5). Settings › Connection shows the address the app uses; it has to match the one tasqx daemon listens on.',
  );
});
