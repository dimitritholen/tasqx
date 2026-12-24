import { staleAfter } from './changes';
import { isGapEvent, isTaskChangedEvent, type EventFrame } from './envelope';
import { isSyncChangedEvent } from './sync';

/**
 * Why the stream can no longer be patched from after `event`, or null when it
 * can (D160). `revs` holds the highest `_rev` it has carried per entity. The
 * daemon stamps every row of one pump with the task's current rev, so a repeat
 * is normal; a lower one means the stream and the store disagree.
 */
export function distrust(event: EventFrame, revs: Map<string, number>): string | null {
  if (isGapEvent(event)) return `gap: ${event.dropped} dropped`;
  if (isSyncChangedEvent(event)) return null;
  if (!isTaskChangedEvent(event)) return `unknown event ${event.event}`;
  const { entity_id: key, _rev: rev, op } = event.data;
  // A stream that speaks a vocabulary this build cannot interpret is not
  // patched from: the view is rebuilt from the baseline.
  if (staleAfter(event.data) === undefined) return `unknown operation ${op}`;
  if (key === undefined || typeof rev !== 'number') return null;
  const seen = revs.get(key);
  if (seen !== undefined && rev < seen) return `non-increasing revision: ${key} ${seen} -> ${rev}`;
  revs.set(key, rev);
  return null;
}
