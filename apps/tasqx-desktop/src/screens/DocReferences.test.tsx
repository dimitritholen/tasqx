import { waitFor } from '@testing-library/react';

import { fails, MEMORY_CAPABILITIES } from '../test/scripted';
import { changeElsewhere, memoryDaemon, openDoc, pane, RUNBOOK, sentTo } from '../test/memory';

const folder = () => pane().getByLabelText('Folder of the repository');
const check = () => pane().getByRole('button', { name: 'Check' });

/** A daemon that looks for the doc's names only when it is told where. */
async function checking(stale: unknown) {
  const { script, server } = memoryDaemon();
  const read = script['memory.get'] as () => unknown;
  script['memory.get'] = ({ workdir }: Record<string, unknown>) => (workdir === undefined ? read() : stale);
  return { it: await openDoc(script), server };
}

describe('the stale references of a memory doc', () => {
  it('are looked for in the folder that was named, and listed', async () => {
    const { it } = await checking({ ...RUNBOOK, stale_refs: ['src/old.rs', 'gone_fn()'] });
    expect(folder()).toHaveValue('');
    expect(check()).toBeDisabled();
    await it.user.type(folder(), 'C:/work/site');
    await it.user.click(check());
    expect(await pane().findByText('gone_fn()')).toBeInTheDocument();
    expect(pane().getByText(/^These 2 names are/)).toHaveTextContent('in the document and not in C:/work/site');
    expect(sentTo(it, 'memory.get').at(-1)).toEqual({ id: 'd1', workdir: 'C:/work/site' });
  });

  it('are not said to be none without saying what can be checked', async () => {
    const { it } = await checking({ ...RUNBOOK, stale_refs: null });
    await it.user.type(folder(), 'C:/work/site{Enter}');
    expect(await pane().findByText(/^No missing name was found/)).toHaveTextContent('That does not prove that all are there. Only a document of that repository is checked: the one its source names, or without one its project.');
  });

  it('are taken away once the doc is another', async () => {
    const { it, server } = await checking({ ...RUNBOOK, stale_refs: ['src/old.rs'] });
    await it.user.type(folder(), 'C:/work/site{Enter}');
    await pane().findByText('src/old.rs');
    await changeElsewhere(it, server, { body: 'Nothing old.' });
    await waitFor(() => expect(pane().queryByText('src/old.rs')).toBeNull());
    expect(folder()).toHaveValue('C:/work/site');
  });

  it('say why when the folder is refused', async () => {
    const { it } = await checking(fails('bad_request', 'workdir is not a folder'));
    await it.user.type(folder(), 'C:/nowhere{Enter}');
    expect(await pane().findByText(/workdir is not a folder/)).toBeInTheDocument();
  });

  it('are not offered by a daemon that cannot look', async () => {
    await openDoc(memoryDaemon(RUNBOOK, { 'core.capabilities': MEMORY_CAPABILITIES }).script);
    expect(pane().queryByRole('region', { name: 'Stale references' })).toBeNull();
  });
});
