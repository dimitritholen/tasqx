import { act, render } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { UserEvent } from '@testing-library/user-event';
import { useState } from 'react';
import type { ReactNode } from 'react';

import { App } from '../App';
import { ConnectionContext } from '../api';
import { BLOCKED_FILTER, loadBaseline, WORKING_FILTER } from '../api/baseline';
import { ConnectionController } from '../api/connection';
import type { Summary, TaskListResult } from '../api/types';
import { reloadLayout, setLayout } from '../shell/layout';
import { reloadTheme } from '../shell/theme';
import { DashboardStore, StoreContext } from '../state/store';
import { ScriptedTransport, taskList, taskRow } from './scripted';
import type { Script } from './scripted';

/**
 * A screen test mounts the whole app: the real store, the real baseline and
 * the real connection over a ScriptedTransport, on the hash the test names.
 * Nothing is stubbed above the socket, so what the screens are asserted on is
 * what the daemon's answers actually produce.
 */

export interface Harness {
  transport: ScriptedTransport;
  store: DashboardStore;
  controller: ConnectionController;
  user: UserEvent;
}

/** One status summary every screen test counts against. */
export const SUMMARY: Summary = {
  groups: [
    { status: 'pending', count: 7, overdue: 2 },
    { status: 'backlog', count: 3, overdue: 0 },
    { status: 'active', count: 1, overdue: 1 },
    { status: 'triage', count: 4, overdue: 0 },
  ],
  generated: '2026-09-19T09:00:00.000Z',
  filter: '',
  all: false,
  store_empty: false,
};

/** What the two extra card reads answer, so the cards have known numbers. */
export const BLOCKED_TOTAL = 2;
/** More completions in the window than the one row the read carries back. */
export const COMPLETED_TOTAL = 918;
/** What `@working` lists, which leaves out the blocked and the backlog tasks. */
export const WORKING_TOTAL = 6;

/** The baseline's reads, answered from one page. Override any of them. */
export function baselineScript(page: TaskListResult, overrides: Script = {}): Script {
  return {
    'project.list': { count: 0, store_empty: false, projects: [] },
    'task.list': (params: Record<string, unknown>) => {
      if (params['filter'] === BLOCKED_FILTER) return taskList([], { total: BLOCKED_TOTAL });
      if (params['limit'] === 1 && params['filter'] === WORKING_FILTER) return taskList([], { total: WORKING_TOTAL });
      if (/^(due|completed)\.after:now/.test(String(params['filter']))) return taskList([]);
      if (String(params['filter']).startsWith('completed.after:')) return taskList([taskRow({ short_id: 99, status: 'done' })], { total: COMPLETED_TOTAL });
      return page;
    },
    'report.summary': SUMMARY,
    'event.list': { count: 0, events: [] },
    ...overrides,
  };
}

/**
 * How the window was left. The detail pane starts closed (D307); a test of
 * what the pane shows opts into the layout of a user who opened it last time.
 */
export type WindowState = { pane?: 'open' | 'closed' };

/** A clean window: no stored layout or theme, a wide viewport, a known hash. */
export function reset(hash: string, { pane = 'closed' }: WindowState = {}): void {
  localStorage.clear();
  reloadLayout();
  reloadTheme();
  if (pane === 'open') setLayout({ inspectorOpen: true });
  Object.defineProperty(window, 'innerWidth', { value: 1400, writable: true, configurable: true });
  window.location.hash = hash;
}

/** The app, built but not connected — the disconnected and loading states. */
export function harness(script: Script, hash = '#/dashboard', window: WindowState = {}): Harness {
  reset(hash, window);
  const transport = new ScriptedTransport(script);
  const store = new DashboardStore();
  const controller = new ConnectionController({
    transport,
    loadBaseline: (client) => loadBaseline(client, store),
    // A probe every half second would show up in every test that reads `calls`.
    heartbeatMs: 0,
  });
  return { transport, store, controller, user: userEvent.setup() };
}

/** What a part of the app needs around it when it is rendered without the app; the connection is never started. */
export function Unconnected({ children }: { children: ReactNode }) {
  const [it] = useState(() => harness({}, window.location.hash));
  return (
    <StoreContext.Provider value={it.store}>
      <ConnectionContext.Provider value={it.controller}>{children}</ConnectionContext.Provider>
    </StoreContext.Provider>
  );
}

export function mount(it: Harness): void {
  render(<App controller={it.controller} store={it.store} />);
}

/** Mount and take the connection live; the baseline has landed on return. */
export async function live(script: Script, hash = '#/dashboard', window: WindowState = {}): Promise<Harness> {
  const it = harness(script, hash, window);
  mount(it);
  await act(async () => {
    await it.controller.start();
  });
  return it;
}

/** Let a hashchange and the reads it triggers settle. */
export async function settle(): Promise<void> {
  await act(async () => {
    await Promise.resolve();
    await Promise.resolve();
  });
}
