import type { ReactNode } from 'react';

import { OPEN_FILTER } from '../api/baseline';
import { projectFilter } from '../api/filter';
import { formatRoute } from '../shell/router';
import { useWidth } from './useFrame';
import { projectName } from '../state/open';
import { useListFocus } from '../ui/useListFocus';
import { count } from './scale';

export type ProjectLoad = { project: string | null; open: number; blocked: number; late: number };

/** Style D2 of the owner's ruling: open work per project, split into unblocked and blocked, with late tasks marked. `children` stand beside the key. */
export function ProjectBars({ rows, children }: { rows: ProjectLoad[]; children?: ReactNode }) {
  const { list, ...focus } = useListFocus<HTMLUListElement>();
  const most = Math.max(1, ...rows.map((row) => row.open));
  return (
    <>
      <ul className="loads" ref={list} {...focus}>
        {rows.map((row) => (
          <Load row={row} most={most} key={row.project ?? ''} />
        ))}
      </ul>
      <p className="viz-legend">
        <span>
          <i className="swatch swatch-sky" aria-hidden="true" /> unblocked
        </span>
        <span>
          <i className="swatch swatch-amber" aria-hidden="true" /> ⊘ blocked
        </span>
        <span>
          <b className="load-late">!</b> late
        </span>
        {children}
      </p>
    </>
  );
}

const SPACE = 2;

function Load({ row, most }: { row: ProjectLoad; most: number }) {
  const [measure, width] = useWidth(160);
  const free = row.open - row.blocked;
  const freeWide = (free / most) * width;
  const blockedWide = (row.blocked / most) * width;
  const split = free > 0 && row.blocked > 0 ? SPACE : 0;
  const body = (
    <>
      <span className="load-name">{projectName(row.project)}</span>
      <span className="load-bar" ref={measure} aria-hidden="true">
        <svg width={width} height={16} viewBox={`0 0 ${width} 16`}>
          {free > 0 && <rect width={Math.max(2, freeWide - split)} height={16} rx={2} className="load-free" />}
          {row.blocked > 0 && <rect x={freeWide} width={Math.max(2, blockedWide)} height={16} rx={2} className="load-blocked" />}
        </svg>
      </span>
      <span className="load-figures" aria-hidden="true">
        <b>{row.open}</b>
        {row.blocked > 0 && <span className="load-hold">⊘{row.blocked}</span>}
        {row.late > 0 && <span className="load-late">!{row.late}</span>}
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
          href={formatRoute({ screen: 'tasks', query: { filter: `${projectFilter(row.project)} (${OPEN_FILTER})` } })}
        >
          {body}
        </a>
      )}
    </li>
  );
}
