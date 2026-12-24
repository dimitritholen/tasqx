import { screen, within } from '@testing-library/react';

import { daemon, DETAIL, open, pane } from '../test/pane';

/** The tooltips name a deadline too, so one that is a whole day has no clock time there either (#151). */
it.each([
  ['2099-12-21T23:59:59Z', /^2099-12-21$/],
  ['2099-12-21T17:30:00Z', /:30:00 [AP]M$/],
])('the pane names %s in its tooltips as a day, or with the time that was typed', async (due, title) => {
  const { script, server } = daemon();
  server.task = { ...DETAIL, due };
  await open(script);
  const fact = within(pane()).getByText('Due', { selector: 'dt' }).nextElementSibling;
  expect(within(pane()).getByText(/^due /, { selector: '.chip' })).toHaveAttribute('title', expect.stringMatching(title));
  expect(fact?.querySelector('.mono')).toHaveAttribute('title', expect.stringMatching(title));
  expect(screen.queryByRole('alert')).toBeNull();
});
