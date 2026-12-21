import { leavingAsks, question } from '../test/closing';
import { button, composer, daemon, held, open } from '../test/pane';
import { fails } from '../test/scripted';

/** The browser build: the browser asks, in its own words, when the tab goes (task 209). */

it('asks with unsaved text and with a write on its way, and not without', async () => {
  const wire = held();
  const { script } = daemon({ 'annotation.add': wire.answer });
  const it = await open(script);
  expect(leavingAsks()).toBe(false);
  await it.user.type(composer(), 'my words');
  expect(leavingAsks()).toBe(true);
  expect(question()).toBeNull();
  await it.user.keyboard('{Enter}');
  expect(leavingAsks()).toBe(true);
  await wire.release({});
  expect(leavingAsks()).toBe(false);
});

it('asks for a write that got no answer until the reader has checked', async () => {
  const it = await open(daemon({ 'task.done': fails('transport_unavailable', 'socket closed') }).script);
  await it.user.click(button('Done'));
  expect(leavingAsks()).toBe(true);
  await it.user.click(button('I have checked what was sent to /tmp/scripted/tasks.db'));
  expect(leavingAsks()).toBe(false);
});
