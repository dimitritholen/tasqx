import { act, cleanup, screen, waitFor, within } from '@testing-library/react';

import { REFRESH_DEBOUNCE_MS } from '../state/debounce';
import { baselineScript, live, SUMMARY } from '../test/harness';
import type { Harness } from '../test/harness';
import type { Script } from '../test/scripted';
import { fails, taskList, taskRow } from '../test/scripted';

/** What is shown is one read (D328): its figures move together, stand still once it is not the last word, and are asked for once. */

type Params = Record<string, unknown>;
const since = (minutes: number) => new Date(Date.now() - minutes * 60_000).toISOString();
/** The dashboard and Charts read whole sets, the page and the counts do not. */
const whole = (params: Params) => params['limit'] === 10_000;

/** One running task, on the page and in every set; `answer` may replace what a read gets. */
function script(answer: { set?: (rows: unknown) => unknown; page?: (rows: unknown) => unknown }, rows = [running()]): Script {
  const base = baselineScript(taskList(rows));
  const list = base['task.list'] as (params: Params) => unknown;
  return {
    ...base,
    'task.list': (params: Params) => {
      if (whole(params)) return answer.set?.(taskList(rows)) ?? taskList(rows);
      return params['limit'] === 50 ? (answer.page?.(taskList(rows)) ?? list(params)) : list(params);
    },
  };
}

const running = (minutes = 50) =>
  taskRow({ short_id: 2, id: 'u2', title: 'Ship the page', status: 'active', created: since(9000), active_since: since(minutes), estimate: 'PT1H', tracked: `PT${minutes}M` });

async function changed(it: Harness): Promise<void> {
  await act(async () => {
    it.transport.pushEvent({ entity: 'task', op: 'stop', short_id: 2, _rev: 9 });
    await new Promise((done) => setTimeout(done, REFRESH_DEBOUNCE_MS + 100));
  });
}

const card = () => document.querySelector('.running-card');

describe('the running card is of the dashboard’s set', () => {
  it('moves with the tiles, whatever the page still holds', async () => {
    const rows = [running(), taskRow({ short_id: 3, id: 'u3', created: since(9000) })];
    let held = false;
    const it = await live(script({ page: () => (held ? new Promise(() => undefined) : undefined) }, rows));
    await waitFor(() => expect(card()).toHaveTextContent('Running · 1'));
    held = true;
    rows[0] = { ...rows[0]!, status: 'pending', active_since: null };
    await changed(it);
    expect(screen.getByRole('button', { name: /^0 Running/ })).toBeInTheDocument();
    expect(card()).toBeNull();
  });

  it('names a running task the page does not hold', async () => {
    await live(script({ page: () => taskList([]) }));
    await waitFor(() => expect(card()).toHaveTextContent('#2Ship the page'));
    expect(within(card() as HTMLElement).getByRole('button', { name: 'Stop #2' })).toBeEnabled();
    expect(card()).not.toHaveTextContent('Show the running task');
  });
});

describe('a clock stands still once what it is drawn from is not the last word', () => {
  beforeEach(() => void vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] }));
  afterEach(() => void vi.useRealTimers());
  const minutes = (n: number) => act(async () => void vi.advanceTimersByTime(n * 60_000));
  const row = () => screen.getByRole('row', { name: /Ship the page/ });

  it('after a failed read: the meter, the tile, the queue and the sidebar', async () => {
    let down = false;
    const failing = script({ set: () => (down ? fails('internal', 'disk full') : undefined) });
    const it = await live(failing, '#/charts');
    const meter = () => screen.getByRole('meter', { name: /#2 against its estimate/ }).getAttribute('aria-valuetext');
    await waitFor(() => expect(meter()).toBe('50m of 1h 0m'));
    down = true;
    await changed(it);
    await minutes(20);
    expect(screen.getByText(/Could not refresh: internal/)).toBeInTheDocument();
    expect(meter()).toBe('50m of 1h 0m');

    down = false;
    await it.user.click(screen.getByRole('link', { name: /^Dashboard/ }));
    await waitFor(() => expect(row()).toHaveTextContent('▶ 1h 10m'));
    down = true;
    await changed(it);
    await minutes(20);
    expect(row()).toHaveTextContent('▶ 1h 10m');
    expect(screen.getByRole('button', { name: /^1 Running/ })).toHaveAccessibleDescription(/#2 · 1h 10m/);
    expect(card()).toHaveTextContent(/Last seen \d\d:\d\d1h 10m/);
  });

  it('and the sidebar says so at once, not at the next tick', async () => {
    for (const hash of ['#/dashboard', '#/tasks']) {
      const it = await live(script({}), hash);
      await waitFor(() => expect(card()).toHaveTextContent('Running · 1'));
      await act(async () => it.controller.stop());
      expect(card(), hash).toHaveTextContent(/Last seen \d\d:\d\d50m/);
      cleanup();
    }
  });

  it('after Stop: the rows of Tasks and the sidebar', async () => {
    const it = await live(script({}), '#/tasks');
    await minutes(5);
    expect(row()).toHaveTextContent('▶ 55m');
    await act(async () => it.controller.stop());
    await minutes(20);
    expect(row()).toHaveTextContent('▶ 55m');
    expect(card()).toHaveTextContent(/Last seen \d\d:\d\d55m/);
  });

  it('after a page that could not be read again: as it was when it was read', async () => {
    let down = false;
    const it = await live(script({ page: () => (down ? fails('internal', 'disk full') : undefined) }), '#/tasks');
    await minutes(5);
    down = true;
    await changed(it);
    await minutes(20);
    expect(row()).toHaveTextContent('▶ 50m');
    expect(card()).toHaveTextContent(/Last seen \d\d:\d\d50m/);
  });
});

describe('the card and a connection that is lost', () => {
  beforeEach(() => void vi.useFakeTimers({ toFake: ['Date', 'setInterval', 'clearInterval'] }));
  afterEach(() => void vi.useRealTimers());

  it('says Last seen as soon as the connection is known to be closed, at the time it closed', async () => {
    const it = await live(script({}), '#/tasks');
    await act(async () => void vi.advanceTimersByTime(300_000));
    it.transport.failConnect = 'gone';
    await act(async () => it.transport.pushClose('gone'));
    expect(it.controller.getState().offline).toBe(false);
    expect(card()).toHaveTextContent(/Last seen \d\d:\d\d55m/);
    expect(within(card() as HTMLElement).getByRole('button', { name: 'Stop #2' })).toBeDisabled();
    await it.controller.stop();
  });
});

describe('one read of the charts is under way at a time', () => {
  it('through four changes of the range: the last one follows the first, and nothing else', async () => {
    const open: { from: string; answer: () => void }[] = [];
    const asked: string[] = [];
    let hold = false;
    const it = await live(
      {
        ...script({}),
        'event.list': (params: Params) => {
          if (!whole(params) || !hold) return { count: 0, events: [] };
          asked.push(String(params['from']));
          return new Promise((done) => open.push({ from: String(params['from']), answer: () => done({ count: 0, events: [] }) }));
        },
      },
      '#/charts',
    );
    await screen.findByRole('slider', { name: /^Burn-up/ });
    hold = true;
    for (const name of ['Quarter', '4 weeks', '8 weeks', 'Quarter', '4 weeks']) await it.user.click(screen.getByRole('button', { name }));
    expect(asked).toHaveLength(1);
    await act(async () => open.shift()!.answer());
    await waitFor(() => expect(asked).toHaveLength(2));
    // What the first one read is no answer to what the screen asks now.
    expect(screen.getByText('Reading the event log for 4 weeks…')).toBeInTheDocument();
    const days = (Date.now() - Date.parse(asked[1]!)) / 86_400_000;
    expect(days).toBeGreaterThan(27);
    expect(days).toBeLessThan(30);
    hold = false;
    await act(async () => open.shift()!.answer());
    expect(await screen.findByRole('slider', { name: /^Burn-up/ })).toHaveAttribute('aria-valuemax', '28');
    expect(asked).toHaveLength(2);
  });

  it('and when the first one never gets an answer, the last one is asked at its deadline', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] });
    let lose = false;
    let asked = 0;
    const event = (params: Params) => (whole(params) && lose && ++asked === 1 ? new Promise(() => undefined) : { count: 0, events: [] });
    const it = await live({ ...script({}), 'event.list': event }, '#/charts');
    await act(async () => void (await vi.advanceTimersByTimeAsync(100)));
    lose = true;
    for (const name of ['Quarter', '4 weeks']) await act(async () => screen.getByRole('button', { name }).click());
    await act(async () => void (await vi.advanceTimersByTimeAsync(29_000)));
    expect(asked).toBe(1);
    await act(async () => void (await vi.advanceTimersByTimeAsync(2000)));
    expect(asked).toBe(2);
    expect(screen.getByRole('slider', { name: /^Burn-up/ })).toHaveAttribute('aria-valuemax', '28');
    await it.controller.stop();
    vi.useRealTimers();
  });
});

it('a summary that is older than the page never hides its running row', async () => {
  const none = { ...SUMMARY, groups: SUMMARY.groups.filter((group) => group.status !== 'active') };
  await live({ ...script({}), 'report.summary': none }, '#/tasks');
  expect(card()).toHaveTextContent('Running · 1');
  expect(within(card() as HTMLElement).getByRole('button', { name: 'Stop #2' })).toBeEnabled();
});

it('the summary counts what the dashboard’s set does not: elsewhere the card is the page’s', async () => {
  await live(script({ page: () => taskList([]) }), '#/tasks');
  expect(SUMMARY.groups.find((group) => group.status === 'active')?.count).toBe(1);
  expect(within(card() as HTMLElement).getByRole('link', { name: 'Show the running task' })).toBeInTheDocument();
});
