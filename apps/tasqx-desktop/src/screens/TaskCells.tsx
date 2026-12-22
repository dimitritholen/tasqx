import type { TaskDetail, TaskRow } from '../api/types';
import { dueDay, elapsed } from '../state/due';
import { relativeTime } from '../state/relative';
import { stalledFacts, stalledOf } from '../state/stalled';

/** What a row of the task table shows of its task: the mark of its state, its tags, and the line under the selected one. */

/** How many tags fit before the rest become "+n". */
const TAGS_SHOWN = 2;

/** `PT6H` → `6h`, `PT1H30M` → `1h 30m`, `P2D` → `2d`; anything else as it came. */
function isoDuration(iso: string): string {
  const match = /^P(?:(\d+)D)?(?:T(?:(\d+)H)?(?:(\d+)M)?(?:\d+(?:\.\d+)?S)?)?$/.exec(iso);
  if (match === null) return iso;
  const [, days, hours, minutes] = match;
  const parts = [days && `${days}d`, hours && `${hours}h`, minutes && `${minutes}m`].filter(Boolean);
  return parts.length === 0 ? '0m' : parts.join(' ');
}

/** The state rail: running, stalled, blocked or waiting, each with a spoken name; pending has no mark. */
export function Rail({ row, now }: { row: TaskRow; now: number }) {
  const stalled = stalledOf(row, now);
  if (stalled !== null) {
    const name = `stalled ${stalled.short}${stalled.holder === null ? '' : `, claimed by ${stalled.holder}`}`;
    return <span className="rail-stalled" role="img" aria-label={name} title={stalledFacts(stalled).join(' · ')}>▷</span>;
  }
  if (row.status === 'active') return <span className="rail-run" role="img" aria-label="running">▶</span>;
  if (row.blocked) return <span className="rail-blocked" role="img" aria-label="blocked">⊘</span>;
  if (row.wait !== null && Date.parse(row.wait) > now) {
    return <span className="rail-wait" role="img" aria-label="waiting">⧗</span>;
  }
  return null;
}

export function Tags({ tags }: { tags: string[] }) {
  const shown = tags.slice(0, TAGS_SHOWN);
  return (
    <span className="tag-list" title={tags.map((tag) => `+${tag}`).join(' ') || undefined}>
      {shown.map((tag) => (
        <span className="tag" key={tag}>
          +{tag}
        </span>
      ))}
      {tags.length > shown.length && <span className="tag-more">+{tags.length - shown.length}</span>}
    </span>
  );
}

/** The newest annotation of the task the pane would show, when its read is in. */
function latestNote(detail: TaskDetail | null, shortId: number): { body: string; created: string } | null {
  if (detail === null || detail.short_id !== shortId || detail.annotations.length === 0) return null;
  return detail.annotations.reduce((newest, note) => (note.created > newest.created ? note : newest));
}

/**
 * With the pane closed the selection opens in place (D307): the facts the pane
 * would lead with, on one line under the band, and the newest note.
 */
export function ContextLine({ row, detail, now, columns }: { row: TaskRow; detail: TaskDetail | null; now: number; columns: number }) {
  const stalled = stalledOf(row, now);
  const facts = stalled === null ? [] : stalledFacts(stalled);
  if (stalled === null && row.status === 'active' && row.active_since !== null) facts.push(`Running ${elapsed(now - Date.parse(row.active_since))}`);
  if (row.due !== null) facts.push(`due ${dueDay(row.due, now)}`);
  if (row.estimate !== null) facts.push(`${isoDuration(row.estimate)} estimate`);
  facts.push(`${row.priority ?? '–'} · ${row.urgency.toFixed(1)}`);
  if (row.tags.length > 0) facts.push(row.tags.map((tag) => `+${tag}`).join(' '));
  const note = latestNote(detail, row.short_id);
  return (
    <span className="task-context" role="gridcell" aria-colspan={columns}>
      <span className="context-facts">
        {facts.map((fact) => (
          <span key={fact}>{fact}</span>
        ))}
      </span>
      {note && (
        <span className="context-note">
          <span className="context-when">{relativeTime(note.created).relative}</span>
          {note.body}
        </span>
      )}
    </span>
  );
}
