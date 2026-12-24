import type { Capabilities } from '../api/envelope';
import type { SyncResult, SyncStatus } from '../api/sync';
import { SCRIPTED_CAPABILITIES } from './capabilities';
import type { Script } from './scripted';

/** `SCRIPTED_CAPABILITIES` plus the methods about sync (D379, D380). */
export const SYNC_CAPABILITIES: Capabilities = {
  ...SCRIPTED_CAPABILITIES,
  methods: [...SCRIPTED_CAPABILITIES.methods, 'sync.status', 'sync.start', 'sync.automatic'],
  params: { ...SCRIPTED_CAPABILITIES.params, 'sync.status': [], 'sync.start': [], 'sync.automatic': ['on'] },
};

export const AT = '2026-09-19T08:55:00.000Z';

/** A store that is set up and has synced; override only what the test is about. */
export const syncStatus = (overrides: Partial<SyncStatus> = {}): SyncStatus => ({
  set_up: true,
  encrypted: true,
  connector: 'dir',
  place: { kind: 'folder', path: 'C:\\Users\\me\\OneDrive\\tasqx' },
  synced_at: AT,
  problem: null,
  automatic: { on: false },
  running: null,
  last: null,
  ...overrides,
});

export const NOT_SET_UP = syncStatus({ set_up: false, encrypted: false, connector: null, place: null, synced_at: null });

export const did = (overrides: Partial<SyncResult> = {}): SyncResult => ({ pushed: false, tasks_new: 0, tasks_updated: 0, ...overrides });

/** A daemon whose `sync.status` is what `now` holds, so a test can change it. */
export function syncDaemon(first: SyncStatus): { now: SyncStatus; script: Script } {
  const daemon = {
    now: first,
    script: {
      'core.capabilities': SYNC_CAPABILITIES,
      'sync.status': () => daemon.now,
      'sync.start': () => {
        daemon.now = { ...daemon.now, running: { by: 'request', since: AT } };
        return { started: true, running: daemon.now.running };
      },
      'sync.automatic': ({ on }: Record<string, unknown>) => {
        daemon.now = { ...daemon.now, automatic: { on: on === true } };
        return daemon.now.automatic;
      },
    } as Script,
  };
  return daemon;
}
