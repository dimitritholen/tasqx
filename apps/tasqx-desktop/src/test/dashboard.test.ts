import { overdueAt } from '../state/due';

afterEach(() => {
  vi.unstubAllEnvs();
  vi.resetModules();
});

/** The dashboard's fixed time is no midnight anywhere: a due date read from it would be a date without a time, late a day later (D53). */
it.each(['UTC', 'Pacific/Auckland', 'Etc/GMT-12', 'Etc/GMT+12'])('a due date from the fixture is a moment, in %s', async (zone) => {
  vi.stubEnv('TZ', zone);
  vi.resetModules();
  const { ago, NOON } = await import('./dashboard');
  expect(new Date(NOON).getHours()).toBe(12);
  expect(overdueAt(ago(0), NOON + 1)).toBe(true);
});
