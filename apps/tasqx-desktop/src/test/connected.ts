import { ApiClient } from '../api/client';
import { DashboardStore } from '../state/store';
import { ScriptedTransport, type Script } from './scripted';

/** A store over a scripted daemon, with no event followed. */

export async function connected(script: Script): Promise<{
  transport: ScriptedTransport;
  store: DashboardStore;
  client: ApiClient;
}> {
  const transport = new ScriptedTransport(script);
  const client = new ApiClient(transport);
  await client.connect();
  await client.loadCapabilities();
  transport.clearCalls();
  const store = new DashboardStore();
  store.attach(client);
  return { transport, store, client };
}
