import type { Check, TaskDetail } from '../api/types';
import { guardOn } from '../state/openTask';
import { useStore } from '../state/store';
import { Button } from '../ui/primitives';
import { PaneInput, usePaneText } from './PaneField';
import { inlineKeys, useFieldFocus } from './paneFocus';
import { NotTaken, Refusal } from './paneParts';
import { useWrite, useWrites } from './paneWrites';

/** What the reader sees of a check: marking or removing it is decided on this. */
export const checkSeen = (id: string) => (task: TaskDetail) => {
  const check = task.checks.find((each) => each.id === id);
  return check === undefined ? undefined : JSON.stringify([check.body, check.state, check.evidence]);
};

/** The field a check's evidence is typed in. */
export const evidenceOf = (check: string) => `evidence:${check}`;

type State = Check['state'];

const MARKS: { state: State; label: string }[] = [
  { state: 'passed', label: 'Passed' },
  { state: 'failed', label: 'Failed' },
  { state: 'open', label: 'Open' },
];

/**
 * Marking with evidence. The daemon keeps the old evidence when none is sent
 * and has no way to clear it, so the field starts empty, the old text stays in
 * the row above it, and the form says which of the two will happen.
 */
export function MarkForm({ task, check, extra, focus, onClose }: { task: TaskDetail; check: Check; extra: string; focus: boolean; onClose: () => void }) {
  const { store } = useStore();
  const { can, paused } = useWrites();
  const enabled = can('check.set');
  const kind = evidenceOf(check.id);
  const { busy, error, run } = useWrite(task.id, kind);
  const [text, setText] = usePaneText(task, kind, check.body);
  const field = useFieldFocus(focus);

  async function mark(state: State): Promise<void> {
    if (!enabled) return;
    const evidence = text.trim();
    const params = { ref: task.id, check_id: check.id, state, ...(evidence === '' ? {} : { evidence }) };
    const sent = await run(async () => void (await store.task.write(task.id, 'check.set', params, guardOn(task, checkSeen(check.id)))));
    if (sent && !store.fields.has(task.id, kind)) onClose();
  }

  return (
    <div
      className="pane-edit"
      role="group"
      aria-label={`Mark check: ${check.body}${extra}`}
      onKeyDown={inlineKeys(onClose)}
    >
      <PaneInput
        field={field}
        label="Evidence"
        rows={2}
        placeholder={enabled ? 'Evidence: what shows it (optional)' : paused}
        value={text}
        enabled={enabled}
        onChange={setText}
      />
      <NotTaken method="check.set" />
      {check.evidence !== null && (
        <p className="pane-hint">{text.trim() === '' ? 'The evidence above stays with it.' : 'This replaces the evidence above.'}</p>
      )}
      <Refusal error={error} />
      <div className="edit-buttons">
        {MARKS.filter(({ state }) => state !== check.state || text.trim() !== '').map(({ state, label }) => (
          <Button key={state} size="sm" disabled={!enabled} aria-busy={busy || undefined} onClick={() => void mark(state)}>
            {state === check.state ? `Still ${label.toLowerCase()}` : label}
          </Button>
        ))}
        <Button size="sm" variant="ghost" onClick={onClose}>
          Close
        </Button>
      </div>
    </div>
  );
}
