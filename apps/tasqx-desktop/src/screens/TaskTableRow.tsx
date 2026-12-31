import type { Ref } from 'react';

import type { TaskDetail, TaskRow } from '../api/types';
import { dueCell, typedDate } from '../state/due';
import { cx } from '../ui/primitives';
import { ContextLine, Rail, Tags } from './TaskCells';
import { UrgencyMeter } from './UrgencyMeter';

interface RowProps {
  row: TaskRow;
  now: number;
  /** Its place in the whole result, which counts the header. */
  rowIndex: number;
  /** The task that is open: the one selected. */
  isOpen: boolean;
  /** The detail to open in place, while the pane is closed. */
  detail: TaskDetail | null | undefined;
  columns: number;
  isTabStop: boolean;
  rowRef: Ref<HTMLDivElement>;
  onChoose: () => void;
  onFocus: () => void;
  onBlur: () => void;
}

export function TaskTableRow({ row, now, rowIndex, isOpen, detail, columns, isTabStop, rowRef, onChoose, onFocus, onBlur }: RowProps) {
  const due = dueCell(row, now);
  const opens = isOpen && detail !== undefined;
  return (
    <div
      className={cx('task-row', opens && 'task-row-open')}
      role="row"
      ref={rowRef}
      aria-rowindex={rowIndex}
      aria-selected={isOpen}
      data-short-id={row.short_id}
      data-task-id={row.id}
      tabIndex={isTabStop ? 0 : -1}
      onClick={onChoose}
      onFocus={onFocus}
      onBlur={onBlur}
    >
      <span className="cell-rail" role="gridcell">
        <Rail row={row} now={now} />
      </span>
      <span className="cell-id" role="gridcell">
        {row.short_id}
      </span>
      <span className="cell-title" role="gridcell" title={row.title}>
        {row.title}
      </span>
      <span className="cell-proj" role="gridcell">
        {row.project ?? ''}
      </span>
      <span className="cell-tags" role="gridcell">
        <Tags tags={row.tags} />
      </span>
      <span className="cell-urg" role="gridcell">
        <UrgencyMeter urgency={row.urgency} priority={row.priority} />
      </span>
      <span className={cx('cell-due', `due-${due.tone}`)} role="gridcell" title={row.due === null ? undefined : typedDate(row.due)}>
        {due.text}
      </span>
      {opens && <ContextLine row={row} detail={detail} now={now} columns={columns} />}
    </div>
  );
}
