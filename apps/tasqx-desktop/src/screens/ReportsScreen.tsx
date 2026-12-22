import { useState } from 'react';

import { useConnection } from '../api';
import type { ApiClient } from '../api/client';
import { projectFilter } from '../api/filter';
import type { Summary, SummaryGroup } from '../api/types';
import { ReadAge } from '../charts/PanelError';
import { navigate } from '../shell/router';
import { useLiveRead } from '../state/useLiveRead';
import { EmptyState, ErrorState, Field, Skeleton } from '../ui/primitives';
import { useListFocus } from '../ui/useListFocus';
import { AppliesLater } from './AppliesLater';

/**
 * `report.summary` as a table: one row per group, a totals row under it. The
 * period windows the tracked time (`since`), not which tasks are counted.
 */

type GroupBy = 'project' | 'status' | 'priority';

const GROUPS: GroupBy[] = ['project', 'status', 'priority'];
const METRICS = ['count', 'est_total', 'tracked_total', 'overdue'];
const PERIODS: { label: string; since?: string }[] = [
  { label: 'All time' },
  { label: 'Last 7 days', since: '-7d' },
  { label: 'Last 30 days', since: '-30d' },
];

const UNITS: Record<string, number> = { D: 86400, H: 3600, M: 60, S: 1 };

/** `PT1H30M` to seconds. The daemon only ever writes D, H, M and S. */
function seconds(iso: string | undefined): number {
  let total = 0;
  for (const [, n, unit] of (iso ?? '').matchAll(/(\d+(?:\.\d+)?)([DHMS])/g)) {
    total += Number(n) * (UNITS[unit as string] as number);
  }
  return total;
}

function spell(secs: number): string {
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  const s = Math.round(secs % 60);
  const parts = [h > 0 && `${h}h`, m > 0 && `${m}m`, s > 0 && `${s}s`].filter(Boolean);
  return parts.length > 0 ? parts.join(' ') : '0s';
}

function sum(groups: SummaryGroup[], pick: (group: SummaryGroup) => number): number {
  return groups.reduce((total, group) => total + pick(group), 0);
}

type ListFocus = ReturnType<typeof useListFocus<HTMLTableSectionElement>>;

function ReportTable({ groupBy, groups, focus: { list, ...focus } }: { groupBy: GroupBy; groups: SummaryGroup[]; focus: ListFocus }) {
  return (
    <table className="report-table" aria-label="Report">
      <thead>
        <tr>
          <th scope="col">{groupBy}</th>
          <th scope="col">Count</th>
          <th scope="col">Estimated</th>
          <th scope="col">Tracked</th>
          <th scope="col">Overdue</th>
        </tr>
      </thead>
      <tbody ref={list} {...focus}>
        {groups.map((group) => {
          const key = group[groupBy];
          return (
            <tr key={key ?? ''}>
              <td>
                {groupBy === 'project' && key !== undefined ? (
                  <button
                    type="button"
                    className="link-btn"
                    onClick={() =>
                      navigate({
                        screen: 'tasks',
                        query: { filter: projectFilter(key) },
                      })
                    }
                  >
                    {key}
                  </button>
                ) : (
                  (key ?? <span className="muted">none</span>)
                )}
              </td>
              <td>{group.count}</td>
              <td>{spell(seconds(group.est_total))}</td>
              <td>{spell(seconds(group.tracked_total))}</td>
              <td>{group.overdue ?? 0}</td>
            </tr>
          );
        })}
      </tbody>
      <tfoot>
        <tr>
          <td>Total</td>
          <td>{sum(groups, (g) => g.count)}</td>
          <td>{spell(sum(groups, (g) => seconds(g.est_total)))}</td>
          <td>{spell(sum(groups, (g) => seconds(g.tracked_total)))}</td>
          <td>{sum(groups, (g) => g.overdue ?? 0)}</td>
        </tr>
      </tfoot>
    </table>
  );
}

interface Report {
  at: number;
  by: GroupBy;
  period: number;
  data: Summary;
}

async function readReport(client: ApiClient, by: GroupBy, period: number): Promise<Report> {
  const since = PERIODS[period]?.since;
  const data = await client.request<Summary>('report.summary', { group_by: by, metrics: METRICS, ...(since !== undefined && { since }) });
  return { at: Date.now(), by, period, data };
}

export function ReportsScreen() {
  const live = useConnection().state.status === 'live';
  const [groupBy, setGroupBy] = useState<GroupBy>('project');
  const [period, setPeriod] = useState(0);
  const read = useLiveRead<Report>('report', `${groupBy} ${period}`, 'reports', (client) => readReport(client, groupBy, period));

  const focus = useListFocus<HTMLTableSectionElement>();

  function body() {
    // The last report stays, whatever happens to the read of a newer one.
    if (read.data !== undefined) {
      const { by, data } = read.data;
      if (data.groups.length > 0) return <ReportTable groupBy={by} groups={data.groups} focus={focus} />;
      return <EmptyState title="Nothing to report" message="No task matches this report yet." />;
    }
    if (read.error !== null) return <ErrorState title="Could not load the report" error={read.error} onRetry={read.retry} />;
    if (!live) return <EmptyState title="Not connected" message="Connect to the tasqx daemon to build a report." />;
    return <Skeleton />;
  }

  return (
    <div className="screen">
      <p className="screen-lede">Throughput, estimates and time spent.</p>
      <div className="report-controls">
        <Field label="Group by">
          <select value={groupBy} onChange={(event) => setGroupBy(event.target.value as GroupBy)}>
            {GROUPS.map((group) => (
              <option key={group} value={group}>
                {group}
              </option>
            ))}
          </select>
        </Field>
        <Field label="Period" hint="windows tracked time">
          <select value={period} onChange={(event) => setPeriod(Number(event.target.value))}>
            {PERIODS.map((item, at) => (
              <option key={item.label} value={at}>
                {item.label}
              </option>
            ))}
          </select>
        </Field>
      </div>
      <AppliesLater behind={read.data !== undefined && (read.data.by !== groupBy || read.data.period !== period)} />
      <ReadAge read={read} />
      {body()}
    </div>
  );
}
