import { count } from '../charts/scale';
import type { Burn } from '../state/history';

/** What a chart of earlier days could not read from the log, in one line; null when it could read all of it (D328). */
export function unloggedNote({ unlogged, removed }: Pick<Burn, 'unlogged' | 'removed'>): string | null {
  const said = [
    unlogged > 0 && `${count(unlogged, 'task')} without a usable log ${unlogged === 1 ? 'counts from its' : 'count from their'} created and completed dates`,
    removed > 0 && `${count(removed, 'removed task')} ${removed === 1 ? 'is' : 'are'} left out`,
  ].filter(Boolean);
  return said.length === 0 ? null : said.join(', ');
}
