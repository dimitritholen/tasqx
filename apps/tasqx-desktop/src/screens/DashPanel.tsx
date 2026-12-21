import type { ReactNode } from 'react';

import { PanelError, StaleNote } from '../charts/PanelError';
import type { useLiveRead } from '../state/useLiveRead';
import { Panel, Skeleton } from '../ui/primitives';

/** One side panel: its own loading and failed states, so one failure leaves the others standing. `stale`: it reads for itself, so it says itself when a newer answer did not come. */
export function DashPanel<T>({
  title,
  side,
  read,
  asked,
  failed,
  skeleton,
  stale = false,
  children,
}: {
  title: string;
  side?: ReactNode;
  read: ReturnType<typeof useLiveRead<T>>;
  asked: string;
  failed: string;
  skeleton: number;
  stale?: boolean;
  children: (data: T) => ReactNode;
}) {
  return (
    <Panel title={title} className="dash-panel" actions={side !== undefined && <span className="panel-side">{side}</span>}>
      {read.data !== undefined ? (
        <>
          {stale && <StaleNote error={read.error} onRetry={read.retry} />}
          {children(read.data)}
        </>
      ) : read.error !== null && !read.loading ? (
        <PanelError title={failed} asked={asked} error={read.error} onRetry={read.retry} />
      ) : (
        <SkeletonLines rows={skeleton} />
      )}
    </Panel>
  );
}

function SkeletonLines({ rows }: { rows: number }) {
  return (
    <div className="panel-skeleton" aria-busy="true">
      {Array.from({ length: rows }, (_, row) => (
        <Skeleton key={row} width={`${92 - ((row * 17) % 30)}%`} />
      ))}
    </div>
  );
}
