import { useState } from 'react';
import type { FormEvent } from 'react';

import type { TaskDetail } from '../api/types';
import { compareRows, EDIT_FIELDS, isStale } from '../state/edit';
import type { TaskDraft } from '../state/edit';
import { FORM } from '../state/editDrafts';
import { paneKey } from '../state/paneFields';
import { useStore } from '../state/store';
import { Button } from '../ui/primitives';
import { OpenOutcome, outcome, Refusal } from './paneParts';
import { useWrites } from './paneWrites';
import { FieldInput } from './taskFields';
import { LeftForGoneTask } from './TaskLeft';

/**
 * The form that edits a task's fields (#694, D160). It saves through the
 * store's draft and carries the revision it was read at; every refusal is
 * shown in the daemon's own words.
 */

/** The form's one write, which outlives the draft. */
function useFormWrite(id: string) {
  const { state } = useStore();
  const { busy = false, error = null, open = false } = state.paneWrites[paneKey(id, FORM)] ?? {};
  return { busy, error, open };
}

/** What a refused or overtaken save offers: the two versions side by side, Reload and Retry. */
function ConflictPanel({ draft, server }: { draft: TaskDraft; server: TaskDetail | null }) {
  const { store } = useStore();
  const { can } = useWrites();
  const enabled = can('task.modify');
  const { busy, error, open } = useFormWrite(draft.id);
  const [comparing, setComparing] = useState(true);
  const rows = compareRows(draft, server);
  const current = server?._rev;
  return (
    <Refusal error={error}>
      <p>
        Changed elsewhere since you started editing (rev {draft.known} → {current ?? '?'}).{' '}
        {outcome({ open })}
      </p>
      {comparing && (
        <table className="compare-table" aria-label="Compare">
          <thead>
            <tr>
              <th scope="col">Field</th>
              <th scope="col">Yours</th>
              <th scope="col">Server now</th>
            </tr>
          </thead>
          <tbody>
            {rows.map((row) => (
              <tr key={row.field} className={row.clash ? 'compare-clash' : undefined}>
                <th scope="row">{row.label}</th>
                <td className="mono">{row.yours === '' ? '—' : row.yours}</td>
                <td className="mono">{row.server === null ? '?' : row.server === '' ? '—' : row.server}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
      <div className="edit-buttons">
        <Button size="sm" aria-pressed={comparing} onClick={() => setComparing(!comparing)}>
          Compare
        </Button>
        <Button size="sm" disabled={!enabled} onClick={() => void store.edits.reload(draft.id)}>
          Reload
        </Button>
        <Button
          size="sm"
          variant="primary"
          aria-busy={busy || undefined}
          disabled={!enabled || current === undefined}
          title="Save your changes over the server's current version"
          onClick={() => void store.edits.save(draft.id, current)}
        >
          Retry
        </Button>
      </div>
    </Refusal>
  );
}

/**
 * The edit form over a draft. `server` is the task as the store last read it
 * (live events keep it current), so a concurrent change shows here the moment
 * it lands, before the user has pressed Save into it.
 */
export function TaskEditor({ draft, server }: { draft: TaskDraft; server: TaskDetail | null }) {
  const { store } = useStore();
  const { can, paused } = useWrites();
  const enabled = can('task.modify');
  const { busy, error, open } = useFormWrite(draft.id);
  const id = draft.shortId;
  const conflicted = !draft.gone && (draft.conflict || (!busy && isStale(draft, server)));

  function onSubmit(event: FormEvent): void {
    event.preventDefault();
    if (enabled && !conflicted && !draft.gone) void store.edits.save(draft.id);
  }

  return (
    <form className="task-editor" aria-label={`Edit #${id}`} onSubmit={onSubmit}>
      <header className="pane-h">
        <div className="pane-crumbs">#{id}</div>
        <h2 data-focus="title" tabIndex={-1}>
          Edit #{id}
        </h2>
        {!enabled && <p className="pane-paused">{paused} · what you typed is kept</p>}
      </header>
      <div className="pane-b pane-fields">
      {!conflicted && !draft.gone && <OpenOutcome task={draft.id} />}
      {draft.gone ? (
        <Refusal error={error}>
          <p>Task #{id} was removed elsewhere. Your changes are kept below so you can copy them. {outcome({ open })}</p>
        </Refusal>
      ) : conflicted ? (
        <ConflictPanel draft={draft} server={server} />
      ) : (
        <Refusal error={error} />
      )}

      {EDIT_FIELDS.map((field) => (
        <FieldInput
          key={field}
          field={field}
          value={draft.values[field]}
          readOnly={!enabled || draft.gone}
          onChange={(value) => store.edits.setValue(draft.id, field, value)}
        />
      ))}

      <div className="edit-buttons">
        {!conflicted && !draft.gone && (
          <Button type="submit" variant="primary" size="sm" disabled={!enabled} aria-busy={busy || undefined}>
            Save
          </Button>
        )}
        <Button size="sm" variant="ghost" onClick={() => store.edits.discard(draft.id)}>
          {draft.gone ? 'Discard draft' : 'Discard'}
        </Button>
      </div>
      {draft.gone && <LeftForGoneTask sel={id} besides={draft.id} />}
      </div>
    </form>
  );
}
