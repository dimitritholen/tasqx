import { OPEN_FILTER } from '../api/baseline';
import { formatRoute } from '../shell/router';
import { useWidth } from './ChartFrame';
import { count } from './scale';

export type ProjectLoad = { project: string | null; open: number; blocked: number; late: number };

/** A project's name as the filter language takes it. */
const quoted = (name: string) => (/^[\w./-]+$/.test(name) ? name : `"${name}"`);

/** Style D2 of the owner's ruling: open work per project, split into ready and blocked, with late tasks marked. */
export function ProjectBars({ rows }: { rows: ProjectLoad[] }) {
  const most = Math.max(1, ...rows.map((row) => row.open));
  return (
    <>
      <ul className="loads">
        {rows.map((row) => (
          <Load row={row} most={most} key={row.project ?? ''} />
        ))}
      </ul>
      <p className="viz-legend">
        <span>
          <i className="swatch swatch-sky" aria-hidden="true" /> ready
        </span>
        <span>
          <i className="swatch swatch-amber" aria-hidden="true" /> ⊘ blocked
        </span>
        <span>
          <b className="load-late">!</b> late
        </span>
      </p>
    </>
  );
}

const SPACE = 2;

function Load({ row, most }: { row: ProjectLoad; most: number }) {
  const [measure, width] = useWidth(160);
  const ready = row.open - row.blocked;
  const readyWide = (ready / most) * width;
  const blockedWide = (row.blocked / most) * width;
  const split = ready > 0 && row.blocked > 0 ? SPACE : 0;
  const body = (
    <>
      <span className="load-name">{row.project ?? 'no project'}</span>
      <span className="load-bar" ref={measure} aria-hidden="true">
        <svg width={width} height={16} viewBox={`0 0 ${width} 16`}>
          {ready > 0 && <rect width={Math.max(2, readyWide - split)} height={16} rx={2} className="load-ready" />}
          {row.blocked > 0 && <rect x={readyWide} width={Math.max(2, blockedWide)} height={16} rx={2} className="load-blocked" />}
        </svg>
      </span>
      <span className="load-figures" aria-hidden="true">
        <b>{row.open}</b>
        <span className="load-hold">{row.blocked > 0 && `⊘${row.blocked}`}</span>
        <span className="load-late">{row.late > 0 && `!${row.late}`}</span>
      </span>
      <span className="sr-only">
        : {count(row.open, 'open task')}, {row.blocked} blocked, {row.late} late
      </span>
    </>
  );
  return (
    <li>
      {row.project === null ? (
        <span className="load">{body}</span>
      ) : (
        <a
          className="load"
          href={formatRoute({ screen: 'tasks', query: { filter: `project:${quoted(row.project)} (${OPEN_FILTER})` } })}
        >
          {body}
        </a>
      )}
    </li>
  );
}
