import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

import { PanelError } from '../charts/PanelError';
import { FakeTransport } from '../test/fakeTransport';
import { ApiClient } from './client';
import { ApiError, type Capabilities } from './envelope';

/** What a person types to set sync up goes to the daemon and to no text (D383, task #335). */

const PASSPHRASE = 'abacus zoom lantern';
const PARAMS = { passphrase: PASSPHRASE, setup: { step: 'save', passphrase: PASSPHRASE } };

const CAPS: Capabilities = {
  api: '1',
  methods: ['core.capabilities', 'sync.setup', 'task.list'],
  params: { 'core.capabilities': [], 'sync.setup': ['passphrase', 'setup'], 'task.list': ['status'] },
  features: [],
  urgency_full: 12,
  default_project: null,
  store: '/tmp/tasks.db',
  store_id: 'secrets-test-store',
};

function answer(t: FakeTransport, rest: Record<string, unknown>): void {
  t.pushLine(JSON.stringify({ tasqx: '1', id: t.sentFrames().at(-1)?.['id'], ...rest }));
}

async function connected(sameUser = true): Promise<{ t: FakeTransport; client: ApiClient }> {
  const t = new FakeTransport();
  t.sameUser = sameUser;
  const client = new ApiClient(t);
  await client.connect();
  const loading = client.loadCapabilities();
  answer(t, { ok: true, result: CAPS });
  await loading;
  return { t, client };
}

const refuse = (t: FakeTransport) => answer(t, { ok: false, error: { code: 'conflict', message: 'another setup is running' } });
const hangUp = (t: FakeTransport) => t.pushClose('eof');

/** The error of a setup that `fail` makes go wrong. */
async function failed(fail: (t: FakeTransport) => void): Promise<ApiError> {
  const { t, client } = await connected();
  const error = client.request('sync.setup', PARAMS).catch((err: unknown) => err);
  expect(t.sent.at(-1)).toContain(PASSPHRASE);
  fail(t);
  return (await error) as ApiError;
}

describe('a request that carries a secret', () => {
  it.each([
    ['is refused', refuse],
    ['loses its connection', hangUp],
  ])('names its method and none of its values when it %s', async (_, fail) => {
    const error = await failed(fail);
    expect(error.asked).toBe('sync.setup');
    expect(`${error.message} ${JSON.stringify(error)}`).not.toContain('abacus');
  });

  it('leaves the secret out of what is shown and out of Copy details', async () => {
    const user = userEvent.setup();
    const error = await failed(hangUp);
    const { container } = render(<PanelError title="Sync could not be set up" error={error} onRetry={() => undefined} />);
    expect(container.innerHTML).not.toContain('abacus');
    await user.click(screen.getByRole('button', { name: 'Copy details' }));
    const copied = await navigator.clipboard.readText();
    expect(copied).toContain('sync.setup → transport_unavailable');
    expect(copied).not.toContain('abacus');
  });
});

describe('whose daemon it is', () => {
  it('is known from the connect, and not before', async () => {
    expect(new ApiClient(new FakeTransport()).sameUser).toBe(false);
    expect((await connected(true)).client.sameUser).toBe(true);
    expect((await connected(false)).client.sameUser).toBe(false);
  });

  it('is unknown again when the next connect fails', async () => {
    const { t, client } = await connected(true);
    t.failConnect = 'gone';
    await expect(client.connect()).rejects.toThrow('gone');
    expect(client.sameUser).toBe(false);
  });
});
