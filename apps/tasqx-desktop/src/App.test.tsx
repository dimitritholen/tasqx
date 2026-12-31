import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';

import { App } from './App';
import { ConnectionController } from './api';
import { reloadLayout } from './shell/layout';
import { navigate } from './shell/router';
import { reloadTheme } from './shell/theme';
import { FakeTransport } from './test/fakeTransport';
import { baselineScript, harness, live, mount } from './test/harness';
import { EDIT_CAPABILITIES, taskDetail, taskList, taskRow } from './test/scripted';

beforeEach(() => {
  localStorage.clear();
  reloadLayout();
  reloadTheme();
  window.location.hash = '';
  Object.defineProperty(window, 'innerWidth', { value: 1400, writable: true, configurable: true });
});

test('mounts the shell on the dashboard', () => {
  render(<App />);
  expect(screen.getByTestId('app')).toBeInTheDocument();
  expect(screen.getByRole('heading', { name: 'Dashboard', level: 1 })).toBeInTheDocument();
  expect(screen.getByRole('navigation', { name: 'Screens' })).toBeInTheDocument();
  expect(screen.getByTestId('connection-status')).toHaveTextContent('disconnected');
  // The detail pane waits until something is opened in it (D307).
  expect(screen.queryByRole('complementary', { name: 'Inspector' })).not.toBeInTheDocument();
  expect(screen.getByTestId('key-strip')).toBeInTheDocument();
});

test('renders the screen the hash asks for', () => {
  navigate({ screen: 'settings', query: {} });
  render(<App />);
  expect(screen.getByRole('heading', { name: 'Settings', level: 1 })).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'Settings' })).toHaveAttribute('aria-current', 'page');
});

test('applies the persisted theme to the document', () => {
  localStorage.setItem('tasqx.desktop.theme', 'light');
  reloadTheme();
  render(<App />);
  expect(document.documentElement.dataset.theme).toBe('light');
});

test('with nothing loaded yet, offline is the cold state alone, and the connection line mirrors it', async () => {
  vi.useFakeTimers();
  try {
    const transport = new FakeTransport();
    transport.failConnect = 'no daemon';
    const controller = new ConnectionController({ transport, loadBaseline: async () => {} });
    render(<App controller={controller} />);
    expect(screen.getByTestId('connection-status')).toHaveTextContent('disconnected');

    await act(async () => {
      await controller.start();
    });
    expect(screen.queryByRole('region', { name: 'Offline' })).toBeNull();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1000);
    });
    const cold = screen.getByRole('region', { name: 'Offline' });
    expect(within(cold).getByRole('heading', { name: 'Can’t reach the daemon yet' })).toBeInTheDocument();
    expect(cold).toHaveTextContent(/Attempt [1-9]\d*/);
    // No copy, so no screen of zeros behind it.
    expect(screen.queryByRole('grid')).toBeNull();
    expect(screen.queryByRole('alert')).toBeNull();

    transport.failConnect = null;
    await act(async () => {
      await vi.advanceTimersByTimeAsync(15_000);
    });
    expect(screen.queryByRole('region', { name: 'Offline' })).toBeNull();
    expect(screen.getByTestId('connection-status')).toHaveTextContent('live');
  } finally {
    vi.useRealTimers();
  }
});

test('Stop on a cold launch stays cold: no screen of zeros, no claim of a copy, and the strip stays READ-ONLY (D307)', async () => {
  // Codex review round 1, finding 3.
  vi.useFakeTimers();
  try {
    const transport = new FakeTransport();
    transport.failConnect = 'no daemon';
    const controller = new ConnectionController({ transport, loadBaseline: async () => {} });
    render(<App controller={controller} />);
    await act(async () => {
      await controller.start();
      await vi.advanceTimersByTimeAsync(1000);
    });
    const cold = screen.getByRole('region', { name: 'Offline' });
    expect(within(screen.getByTestId('key-strip')).getByText('READ-ONLY')).toBeInTheDocument();

    await act(async () => {
      within(cold).getByRole('button', { name: 'Stop' }).click();
      await vi.advanceTimersByTimeAsync(0);
    });
    const stopped = screen.getByRole('region', { name: 'Offline' });
    expect(within(stopped).getByRole('heading', { name: 'Can’t reach the daemon yet' })).toBeInTheDocument();
    expect(stopped).toHaveTextContent('not retrying');
    expect(stopped).not.toHaveTextContent(/last copy/i);
    expect(within(stopped).queryByRole('button', { name: 'Stop' })).toBeNull();
    expect(within(stopped).getByRole('button', { name: /Try again/ })).toBeInTheDocument();
    expect(screen.queryByRole('grid')).toBeNull();
    expect(screen.queryByText(/^0$/)).toBeNull();
    expect(within(screen.getByTestId('key-strip')).getByText('READ-ONLY')).toBeInTheDocument();

    transport.failConnect = null;
    await act(async () => {
      within(stopped).getByRole('button', { name: /Try again/ }).click();
      await vi.advanceTimersByTimeAsync(100);
    });
    expect(screen.getByTestId('connection-status')).toHaveTextContent('live');
  } finally {
    vi.useRealTimers();
  }
});

test('the dashboard’s top bar sums up the open, overdue and running tasks once there is a copy, and not before (D307)', async () => {
  // Codex review round 1: the mockup's dashboard has a top-bar summary; ours had none.
  const before = render(<App />);
  expect(document.querySelector('.topbar-summary')).toBeNull();
  before.unmount();

  const rows = [
    taskRow({ short_id: 1, due: '2020-01-01T00:00:00Z' }),
    taskRow({ short_id: 2, status: 'active', active_since: new Date().toISOString() }),
    taskRow({ short_id: 3, status: 'backlog' }),
  ];
  await live(baselineScript(taskList(rows)), '#/dashboard');
  const summary = document.querySelector('.topbar-summary') as HTMLElement;
  // Counted in the set the tiles and panels are drawn from (D328).
  await waitFor(() => expect(summary).toHaveTextContent('3 open'));
  expect(summary).toHaveTextContent('1 overdue');
  expect(summary).toHaveTextContent('▶ 1 running');
});

describe('the command palette and the refresh key', () => {
  const PAGE = taskList([taskRow({ short_id: 1 })], { total: 1 });

  it('carries Refresh and the five dashboard filters', async () => {
    const it = await live(baselineScript(PAGE));

    await it.user.click(screen.getByRole('button', { name: 'Search' }));
    const commands = screen.getAllByRole('option').map((option) => option.textContent ?? '');

    expect(screen.getByRole('option', { name: 'Refresh' })).toBeInTheDocument();
    for (const label of ['Open', 'Running', 'Overdue', 'Blocked', 'Done, last 7 days']) {
      expect(commands.some((command) => command.startsWith(`Tasks: ${label}`))).toBe(true);
    }
  });

  it('runs a filter command as a navigation to Tasks', async () => {
    const it = await live(baselineScript(PAGE));

    await it.user.click(screen.getByRole('button', { name: 'Search' }));
    await it.user.click(screen.getByRole('option', { name: 'Tasks: Overdue' }));

    await waitFor(() => expect(window.location.hash).toBe('#/tasks?filter=due.before%3Anow+%28due.before%3A0d+or+due.after%3A0d%29+%28status%3Apending+or+status%3Aactive+or+status%3Abacklog%29'));
  });

  // With the days of yesterday it would be a filter of its own, and not this view.
  it('a filter command counts its days from the day it is run', async () => {
    const it = await live(baselineScript(PAGE));
    vi.useFakeTimers({ toFake: ['Date'], now: Date.now() + 86_400_000 });
    await it.user.click(screen.getByRole('button', { name: 'Search' }));
    await it.user.click(screen.getByRole('option', { name: 'Tasks: Done, last 7 days' }));
    await waitFor(() => expect(window.location.hash).toBe('#/tasks?view=done-week'));
    vi.useRealTimers();
  });

  it('r and the toolbar button re-run the baseline while live', async () => {
    const it = await live(baselineScript(PAGE));
    it.transport.clearCalls();

    await it.user.keyboard('r');
    await waitFor(() => expect(it.transport.countOf('report.summary')).toBe(1));
    expect(it.controller.getState().resyncReasons.at(-1)).toBe('manual refresh');

    await it.user.click(screen.getByRole('button', { name: 'Refresh' }));
    await waitFor(() => expect(it.transport.countOf('report.summary')).toBe(2));
  });
});

describe('losing the daemon mid-edit (D160 reconnect)', () => {
  const PAGE = taskList([taskRow({ short_id: 2 })], { total: 1 });

  async function tick(ms: number): Promise<void> {
    await act(async () => {
      await vi.advanceTimersByTimeAsync(ms);
    });
  }

  it('shows the banner after 1 s with the next retry, stops on Stop, and comes back with route, filter, selection and draft intact', async () => {
    vi.useFakeTimers();
    try {
      const it = harness(
        baselineScript(PAGE, {
          'core.capabilities': EDIT_CAPABILITIES,
          'task.get': taskDetail({ short_id: 2, title: 'Server title', _rev: 3 }),
        }),
        '#/tasks?filter=project%3Atasqx&sel=2',
        // The draft is edited in the pane, so the window has it open.
        { pane: 'open' },
      );
      mount(it);
      await act(async () => {
        await it.controller.start();
      });
      await tick(0);
      act(() => {
        it.store.edits.open(it.store.getState().selected.data!);
        it.store.edits.setValue('uuid-2', 'title', 'Typed while connected');
      });
      const hash = window.location.hash;

      it.transport.failConnect = 'daemon down';
      act(() => it.transport.pushClose('daemon restarted'));
      await tick(999);
      expect(screen.queryByRole('region', { name: 'Offline' })).toBeNull();
      expect(screen.getByTestId('connection-status')).not.toHaveTextContent('live');
      await tick(1);
      // A copy is on screen, so this is the warm notice: read-only, retrying.
      const banner = screen.getByRole('region', { name: 'Offline' });
      expect(banner).toHaveTextContent(/Next try in \d+ s\./);
      expect(screen.getByTestId('key-strip')).toHaveTextContent('READ-ONLY');

      // Stop: no more attempts, however long it is left.
      act(() => fireEvent.click(within(banner).getByRole('button', { name: 'Stop' })));
      await tick(0);
      const connects = it.transport.connects;
      await tick(60_000);
      expect(it.transport.connects).toBe(connects);
      expect(screen.getByRole('region', { name: 'Offline' })).toHaveTextContent('Offline, not retrying.');

      it.transport.failConnect = null;
      it.transport.clearCalls();
      const subscribesBefore = it.transport.sentFrames().filter((frame) => frame['method'] === 'subscribe').length;
      act(() => fireEvent.click(screen.getByRole('button', { name: 'Try again' })));
      await tick(0);

      expect(it.controller.getState()).toMatchObject({ status: 'live', stale: false, offline: false });
      expect(it.transport.sentFrames().filter((frame) => frame['method'] === 'subscribe')).toHaveLength(subscribesBefore + 1);
      for (const method of ['core.capabilities', 'project.list', 'task.list', 'report.summary', 'task.get']) {
        expect(it.transport.methods).toContain(method);
      }
      expect(it.transport.calls.find((call) => call.method === 'task.list')?.params).toMatchObject({ filter: 'project:tasqx' });
      expect(window.location.hash).toBe(hash);
      const inspector = screen.getByRole('complementary', { name: 'Inspector' });
      expect(within(inspector).getByLabelText('Title')).toHaveValue('Typed while connected');
      expect(screen.queryByRole('region', { name: 'Offline' })).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});
