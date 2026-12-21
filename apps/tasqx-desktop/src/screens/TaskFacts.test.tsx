import { screen, within } from '@testing-library/react';

import { daemon, DETAIL, open, pane } from '../test/pane';

/** The dates of a task in a window west of UTC, where midnight UTC is still the day before (D329). */

const zone = process.env['TZ'];

beforeEach(() => {
  process.env['TZ'] = 'America/Los_Angeles';
  // Noon there on Thursday 14 January.
  vi.useFakeTimers({ toFake: ['Date'], now: new Date('2027-01-14T20:00:00Z') });
});

afterEach(() => {
  vi.useRealTimers();
  if (zone === undefined) delete process.env['TZ'];
  else process.env['TZ'] = zone;
});

it('Wait and Scheduled are moments, shown on the day they fall on here; only Due is a date', async () => {
  expect(new Date().getHours()).toBe(12);
  const midnight = '2027-01-15T00:00:00Z';
  const { script, server } = daemon();
  server.task = { ...DETAIL, due: midnight, scheduled: midnight, wait: midnight };
  await open(script);
  const fact = (label: string) => within(pane()).getByText(label, { selector: 'dt' }).nextElementSibling;
  expect(fact('Due')).toHaveTextContent(/^tomorrow · /);
  expect(fact('Scheduled')).toHaveTextContent(/^today 16:00 · in 4h$/);
  expect(fact('Wait')).toHaveTextContent(/^today 16:00 · in 4h$/);
  expect(screen.queryByRole('alert')).toBeNull();
});
