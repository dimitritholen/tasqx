import type { AutomaticSync, SyncEnded, SyncError, SyncPlace, SyncResult, SyncRunning } from '../api/sync';
import { relativeTime, type RelativeTime } from '../state/relative';

/** What Settings says of sync, in words for who never read the docs. */

/** A moment in a sentence, and the same spelled out for the `title`. */
export function when(at: string | null, now: number): RelativeTime {
  const { relative, absolute } = relativeTime(at, now);
  return { relative: relative === 'now' ? 'just now' : relative, absolute };
}

/** The daemon's own text as a sentence, without the name of the command it starts with. */
export const said = (message: string): string => message.replace(/^sync: /, '').replace(/^[a-z](?=[a-z]* )/, (first) => first.toUpperCase());

export function placeWords(place: SyncPlace | null, connector: string | null): string {
  if (place?.kind === 'folder') return place.path ?? '';
  if (place?.kind === 'bucket') return `${place.object_key ?? ''} in the bucket ${place.bucket ?? ''}`;
  return `Not known. It goes through “${connector ?? ''}”.`;
}

const tasks = (count: number, what: string): string => `${count} ${what} ${count === 1 ? 'task' : 'tasks'}`;

/** What came in and whether anything was sent. */
export function didWords({ tasks_new, tasks_updated, pushed }: SyncResult): string {
  const counts = [tasks_new > 0 && tasks(tasks_new, 'new'), tasks_updated > 0 && tasks(tasks_updated, 'changed')].filter(Boolean);
  if (counts.length === 0 && !pushed) return 'Nothing new: no tasks came in, and there was nothing to send.';
  const came = counts.length === 0 ? 'No tasks' : counts.join(' and ');
  return `${came} came in. ${pushed ? 'This computer sent its tasks.' : 'There was nothing to send.'}`;
}

export function runningWords({ by }: SyncRunning): string {
  if (by === 'elsewhere') return 'A sync is running in another program, such as a terminal.';
  const who = by === 'automatic' ? 'Syncing automatically' : 'Syncing';
  return `${who}. You can go on working.`;
}

/** How the last sync ended. It can be an automatic one that came after the one somebody asked for, so it says which. */
export function endedWords({ by, ok, result }: SyncEnded, ago: string): string {
  if (!ok || result === undefined) return `The last ${by === 'automatic' ? 'automatic sync' : 'sync'} did not finish.`;
  return `Synced${by === 'automatic' ? ' automatically' : ''} ${ago}. ${didWords(result)}`;
}

/** What a person does about it. The daemon says `not_found` of one thing only: the program of the connector. */
export const helpWords = ({ code }: SyncError): string =>
  code === 'not_found'
    ? 'Sync needs this second small program, and tasqx does not find it on this computer. Put it beside tasqx, or install tasqx again.'
    : 'You do this in a terminal.';

/** Why automatic sync does not go well while it still tries. */
export const triesWords = ({ tries }: NonNullable<AutomaticSync['failed']>, since: string): string =>
  `Automatic sync ${tries === 1 ? `did not work ${since}` : `did not work ${tries} times, the first time ${since}`}. It tries again automatically, so you do not have to do anything. What you change stays on this computer until then.`;
