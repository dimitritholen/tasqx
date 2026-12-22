import { act, screen, waitFor } from '@testing-library/react';

import type { Harness } from './harness';

/** The daemon goes and comes back, for the tests of what a screen does meanwhile (#127). */

/** Take the daemon away, and wait until the app says so. */
export async function cutOff(it: Harness): Promise<HTMLElement> {
  it.transport.failConnect = 'no daemon';
  await act(async () => it.transport.pushClose('daemon stopped'));
  await waitFor(() => expect(it.controller.getState().offline).toBe(true), { timeout: 3000 });
  return screen.getByRole('region', { name: 'Offline' });
}

/** Bring it back, and connect now. */
export async function bringBack(it: Harness): Promise<void> {
  it.transport.failConnect = null;
  await act(async () => void (await it.controller.retryNow()));
  await waitFor(() => expect(it.controller.getState().status).toBe('live'));
}

export const notice = (): HTMLElement => screen.getByRole('region', { name: 'Offline' });

/** Go to another screen by its address, as a link does. */
export async function visit(hash: string): Promise<void> {
  await act(async () => {
    window.location.hash = hash;
    await new Promise((done) => setTimeout(done, 0));
  });
}

/** Let the reads that are out land. */
export const tick = () => act(async () => void (await new Promise((done) => setTimeout(done, 20))));
