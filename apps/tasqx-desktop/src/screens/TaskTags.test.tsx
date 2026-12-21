import { waitFor, within } from '@testing-library/react';

import { fails } from '../test/scripted';
import { button, changed, daemon, DETAIL, goOffline, open, pane } from '../test/pane';

const tagged = (...tags: string[]) => ({ ...DETAIL, tags });

describe('tags in the task pane (#107)', () => {
  it('adds what was typed as tags, plus or not, and shows the daemon’s copy', async () => {
    const { script, server } = daemon({
      'tag.add': () => {
        server.task = tagged('launch', 'mobile');
        return { short_id: 2, tags: ['launch', 'mobile'] };
      },
    });
    server.task = tagged();
    const it = await open(script);
    await it.user.click(button('Add a tag'));
    await it.user.keyboard('+Launch mobile{Enter}');
    expect(await within(pane()).findByRole('button', { name: 'Remove tag +launch' })).toBeInTheDocument();
    expect(it.transport.calls.find((call) => call.method === 'tag.add')?.params).toEqual({ ref: 'uuid-2', tags: ['Launch', 'mobile'] });
    expect(within(pane()).getByLabelText('New tag')).toHaveValue('');
  });

  it('asks before it removes one, and names it', async () => {
    const { script, server } = daemon({
      'tag.remove': () => {
        server.task = tagged('mobile');
        return { short_id: 2 };
      },
    });
    server.task = tagged('launch', 'mobile');
    const it = await open(script);
    await it.user.click(button('Remove tag +launch'));
    const ask = within(pane()).getByRole('group', { name: 'Remove tag +launch' });
    expect(ask).toHaveTextContent('Remove +launch from #2?');
    expect(within(ask).getByRole('button', { name: 'Keep' })).toHaveFocus();
    // A letter at the question is not a command, and Esc answers it alone.
    await it.user.keyboard('d{Escape}');
    expect(it.transport.countOf('task.done')).toBe(0);
    expect(it.transport.countOf('tag.remove')).toBe(0);
    expect(button('Remove tag +launch')).toHaveFocus();

    await it.user.click(button('Remove tag +launch'));
    await it.user.click(button('Remove tag'));
    await waitFor(() => expect(within(pane()).getByText('Removed +launch.')).toBeInTheDocument());
    expect(it.transport.calls.filter((call) => call.method === 'tag.remove').map((call) => call.params)).toEqual([
      { ref: 'uuid-2', tags: ['launch'] },
    ]);
    await waitFor(() => expect(button('Remove tag +mobile')).toHaveFocus());
  });

  it('a tag removed elsewhere takes its question with it, and never asks about its neighbour', async () => {
    const { script, server } = daemon();
    server.task = tagged('launch', 'mobile');
    const it = await open(script);
    await it.user.click(button('Remove tag +launch'));
    server.task = { ...tagged('mobile'), _rev: 8 };
    changed(it, 'tag.remove');
    expect(await within(pane()).findByText('+launch was already gone; nothing was removed.')).toBeInTheDocument();
    expect(within(pane()).queryByRole('group', { name: /Remove tag/ })).toBeNull();
    expect(it.transport.countOf('tag.remove')).toBe(0);
  });

  it('a removal that lost the race says so and shows what is there now', async () => {
    const { script, server } = daemon({
      'tag.remove': () => {
        server.task = tagged('mobile');
        return fails('not_found', 'task #2 has no tag `launch`');
      },
    });
    server.task = tagged('launch', 'mobile');
    const it = await open(script);
    await it.user.click(button('Remove tag +launch'));
    await it.user.click(button('Remove tag'));
    expect(await within(pane()).findByText('+launch was already gone; nothing was removed.')).toBeInTheDocument();
    expect(button('Remove tag +mobile')).toBeInTheDocument();
  });

  it('does not claim that nothing was removed when the connection dropped on the way', async () => {
    const { script, server } = daemon();
    server.task = tagged('launch');
    const it = await open(script);
    it.transport.script['tag.remove'] = () => {
      server.task = tagged();
      it.transport.pushClose('daemon restarted');
      return new Promise(() => undefined);
    };
    await it.user.click(button('Remove tag +launch'));
    await it.user.click(button('Remove tag'));
    expect(await within(pane()).findByText('+launch is gone.')).toBeInTheDocument();
  });

  it('keeps a refused tag in the field, in the daemon’s words', async () => {
    const { script } = daemon({ 'tag.add': fails('bad_request', '`a,b` is not a tag') });
    const it = await open(script);
    await it.user.click(button('Add a tag'));
    await it.user.keyboard('a,b{Enter}');
    expect(await within(pane()).findByRole('alert')).toHaveTextContent('bad_request `a,b` is not a tag');
    expect(within(pane()).getByLabelText('New tag')).toHaveValue('a,b');
  });

  it('offline, an open question cannot be answered yes', async () => {
    const { script, server } = daemon();
    server.task = tagged('launch');
    const it = await open(script);
    await it.user.click(button('Remove tag +launch'));
    await goOffline(it);
    expect(button('Remove tag')).toBeDisabled();
    expect(button('Add a tag')).toBeDisabled();
  });
});
