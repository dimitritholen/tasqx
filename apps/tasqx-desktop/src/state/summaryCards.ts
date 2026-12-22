import type { Summary } from '../api/types';
import { OPEN_STATUSES } from './open';
import type { DashboardState } from './store';

/** The six summary cards, derived from the one summary slice. */
export interface Cards {
  /** Neither finished, dropped nor a proposal: what `OPEN_FILTER` lists, running tasks included. */
  open: number;
  active: number;
  overdue: number;
  blocked: number;
  /** Proposals in triage (D238), outside `open`. */
  triage: number;
  completed: number;
  /** The working set: what the Tasks link opens. */
  working: number;
}

function groupCount(summary: Summary | null, status: string): number {
  return summary?.groups.find((group) => group.status === status)?.count ?? 0;
}

export function selectCards(state: Pick<DashboardState, 'summary'>): Cards {
  const { report, blocked, completed, working } = state.summary.data;
  return {
    open: OPEN_STATUSES.reduce((sum, status) => sum + groupCount(report, status), 0),
    active: groupCount(report, 'active'),
    overdue: (report?.groups ?? []).reduce((sum, group) => sum + (group.overdue ?? 0), 0),
    blocked,
    triage: groupCount(report, 'triage'),
    completed,
    working,
  };
}
