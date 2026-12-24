import { screen, within } from '@testing-library/react';

import { clock } from '../state/due';
import { everything, LOADED, SCREENS } from '../test/everything';
import { live } from '../test/harness';
import { cutOff, notice, tick, visit } from '../test/offline';

/** What a screen does while the daemon is away (#127): the time of its own copy, or that there is none. */

/** Local, so that it is the 19th in every zone. */
const at = (time: string) => new Date(`2026-09-19T${time}:00`).getTime();
const snapshot = (time: string) => `snapshot ${clock(at(time))}`;


beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(at('09:00'));
});
afterEach(() => void vi.useRealTimers());

const main = () => screen.getByRole('main');

describe('the time of the copy', () => {
  it.each(SCREENS)('%s says when it was read, which is not when the connection went', async (name) => {
    const it = await live(everything(), `#/${name}`);
    await LOADED[name]();
    await tick();
    vi.setSystemTime(at('09:30'));
    const region = await cutOff(it);
    expect(region).toHaveTextContent(`Offline since ${clock(at('09:30'))}.`);
    expect(region).toHaveTextContent(snapshot('09:00'));
    expect(region).not.toHaveTextContent('planned');
    await it.controller.stop();
  });

  it('is of each screen apart, and the oldest of the reads of one', async () => {
    const it = await live(everything(), '#/tasks');
    await LOADED.tasks();
    vi.setSystemTime(at('09:10'));
    await visit('#/notes');
    await LOADED.notes();
    vi.setSystemTime(at('09:20'));
    await visit('#/projects');
    await LOADED.projects();
    await cutOff(it);
    // The list came with the connection, the counts beside it later.
    expect(notice()).toHaveTextContent(snapshot('09:00'));
    await visit('#/notes');
    expect(notice()).toHaveTextContent(snapshot('09:10'));
    await visit('#/tasks');
    expect(notice()).toHaveTextContent(snapshot('09:00'));
    await it.controller.stop();
  });

  it('says the day too when that is not today', async () => {
    const it = await live(everything(), '#/tasks');
    await LOADED.tasks();
    vi.setSystemTime(at('09:00') + 3 * 86_400_000);
    expect(await cutOff(it)).toHaveTextContent(`snapshot 19 Sep ${clock(at('09:00'))}`);
    await it.controller.stop();
  });
});

describe('a screen that never read anything', () => {
  it.each(['triage', 'memory', 'notes', 'graph', 'charts', 'reports'])('%s is cold, though the window has a copy of others', async (name) => {
    const it = await live(everything(), '#/tasks');
    await LOADED.tasks();
    await cutOff(it);
    await visit(`#/${name}`);
    const region = notice();
    expect(within(region).getByRole('heading', { name: 'Can’t reach the daemon yet' })).toBeInTheDocument();
    expect(within(region).getByRole('button', { name: 'Retry now' })).toBeEnabled();
    expect(within(region).getByRole('link', { name: 'Connection settings' })).toHaveAttribute('href', '#/settings');
    expect(region).not.toHaveTextContent('snapshot');
    // Nothing else stands there: no empty list, no zero.
    expect(within(main()).queryByRole('grid')).toBeNull();
    expect(within(main()).queryByText('Not connected')).toBeNull();
    await visit('#/tasks');
    expect(notice()).toHaveTextContent(snapshot('09:00'));
    await it.controller.stop();
  });

  it('Settings is never cold while there is a copy, and claims none of its own', async () => {
    const it = await live(everything(), '#/settings');
    const region = await cutOff(it);
    expect(region).toHaveTextContent('changes are paused');
    expect(region).not.toHaveTextContent('snapshot');
    expect(within(main()).getByRole('heading', { name: 'Connection' })).toBeInTheDocument();
    await it.controller.stop();
  });
});
