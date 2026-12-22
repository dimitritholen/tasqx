import type { CSSProperties } from 'react';

import { useConnection } from '../api';
import { urgencyBand, urgencyCells } from '../state/due';
import { cx } from '../ui/primitives';

/** The urgency at which a gauge is full, as the daemon publishes it (D369); null while none has said so. */
export const useUrgencyFull = (): number | null => useConnection().client.urgencyFull;

/** The same for a screen reader, which reads it as its letter and figure: a meter only where it is read against something. */
function spoken(urgency: number, full: number | null, text: string) {
  if (full === null) return { role: 'img', 'aria-label': `Urgency ${text}` };
  return { role: 'meter', 'aria-label': 'Urgency', 'aria-valuemin': 0, 'aria-valuemax': full, 'aria-valuenow': Math.min(urgency, full), 'aria-valuetext': text };
}

/**
 * The house-style urgency cell (§5–§6): the priority letter, a four-cell gauge
 * and the figure, coloured by band. A daemon that does not say when the gauge
 * is full gets the letter and the figure alone (D369).
 */
export function UrgencyMeter({ urgency, priority = null }: { urgency: number; priority?: string | null }) {
  const full = useUrgencyFull();
  const figure = urgency.toFixed(1);
  return (
    <span
      className={cx('urg', full !== null && `urg-${urgencyBand(urgency, full)}`)}
      {...spoken(urgency, full, priority === null ? figure : `${priority} ${figure}`)}
      title={`urgency ${figure}`}
    >
      <span className="urg-p" aria-hidden="true">
        {priority ?? '–'}
      </span>
      {full !== null && (
        <span className="gauge" aria-hidden="true">
          {urgencyCells(urgency, full).map((fill, cell) => (
            <i key={cell} style={{ '--fill': fill } as CSSProperties} />
          ))}
        </span>
      )}
      <span className="urg-fig" aria-hidden="true">
        {figure}
      </span>
    </span>
  );
}
