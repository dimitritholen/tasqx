import { ApiError } from '../api/envelope';
import { count as counted } from '../charts/scale';
import { lastDays } from '../state/days';
import { accountFor } from '../state/history';
import type { Account } from '../state/history';
import { PANEL_DAYS } from '../state/panels';
import type { DashSet } from '../state/panels';
import { historyGap } from './tileFacts';

/** What the open trend cannot vouch for, in words; null when it can for all of it. */
export function caveat(set: DashSet | undefined): string | null {
  if (set === undefined || set.events instanceof ApiError || historyGap(set) !== null) return null;
  return accountOf(accountFor(set.tasks, set.events.rows, lastDays(set.at, PANEL_DAYS)[0]!, set.tasks));
}

/** The tasks a chart of earlier days cannot vouch for, said once beside it (D328). */
export function accountOf({ unexplained, imported }: Account): string | null {
  const said: string[] = [];
  if (unexplained > 0)
    said.push(`The log does not explain ${counted(unexplained, 'task')} in these days: removed since, or dated by a clock that was off.`);
  if (imported > 0) said.push(`${counted(imported, 'imported task')} ${imported === 1 ? 'is' : 'are'} drawn as now, without a history to go by.`);
  return said.length === 0 ? null : said.join(' ');
}
