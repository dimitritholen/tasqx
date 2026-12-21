import { useState } from 'react';
import type { FormEvent } from 'react';

import type { TaskDetail } from '../api/types';
import { compareRows, EDIT_FIELDS, EDIT_LABELS, isStale } from '../state/edit';
import type { EditField, TaskDraft } from '../state/edit';
import { useStore } from '../state/store';
import { Button, Field } from '../ui/primitives';
import { Refusal } from './paneParts';
import { useWrite, useWrites } from './paneWrites';
import { NO_PREFILL, setSelection } from './route';
import type { Prefill } from './route';
import { LeftForGoneTask } from './TaskLeft';
import { splitTags } from './TaskTags';

/**
 * The two forms that write a task's fields (#694, D160): editing one, which
 * saves through the store's draft and carries the revision it was read at, and
 * making one. Every refusal is shown in the daemon's own words.
 */

const DATE_HINT = 'today, fri, +3d, 2026-10-12';

const PRIORITIES = [
  { value: '', label: 'None' },
  { value: 'H', label: 'H' },
  { value: 'M', label: 'M' },
  { value: 'L', label: 'L' },
];

/** The project names to choose from, plus the current one if it is archived or unknown. */
function useProjectNames(current: string): string[] {
  const { state } = useStore();
  const names = state.projects.data.filter((project) => !project.archived).map((project) => project.name);
  return current === '' || names.includes(current) ? names : [current, ...names];
}

function FieldInput({
  field,
  value,
  readOnly,
  onChange,
}: {
  field: EditField;
  value: string;
  readOnly: boolean;
  onChange: (value: string) => void;
}) {
  const projects = useProjectNames(field === 'project' ? value : '');
  if (field === 'priority' || field === 'project') {
    const options = field === 'priority' ? PRIORITIES : [{ value: '', label: 'None' }, ...projects.map((name) => ({ value: name, label: name }))];
    return (
      <Field label={EDIT_LABELS[field]}>
        <select value={value} disabled={readOnly} onChange={(event) => onChange(event.target.value)}>
          {options.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
      </Field>
    );
  }
  const hint = field === 'title' ? undefined : `${field === 'estimate' ? '2h, 45m, PT1H30M' : DATE_HINT} — empty clears it`;
  return (
    <Field label={EDIT_LABELS[field]} hint={hint}>
      <input
        type="text"
        value={value}
        readOnly={readOnly}
        spellCheck={field === 'title'}
        autoComplete="off"
        onChange={(event) => onChange(event.target.value)}
      />
    </Field>
  );
}

/** What a refused or overtaken save offers: the two versions side by side, Reload and Retry. */
function ConflictPanel({ draft, server }: { draft: TaskDraft; server: TaskDetail | null }) {
  const { store } = useStore();
  const { can } = useWrites();
  const enabled = can('task.modify');
  const [comparing, setComparing] = useState(true);
  const rows = compareRows(draft, server);
  const current = server?._rev;
  return (
    <Refusal error={draft.error}>
      <p>
        Changed elsewhere since you started editing (rev {draft.baseRev} → {current ?? '?'}). Nothing of yours was
        saved.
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
          aria-busy={draft.saving || undefined}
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
  const id = draft.shortId;
  const conflicted = !draft.gone && (draft.conflict || (!draft.saving && isStale(draft, server)));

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
      {draft.gone ? (
        <Refusal error={draft.error}>
          <p>Task #{id} was removed elsewhere. Your changes are kept below so you can copy them; nothing was saved.</p>
        </Refusal>
      ) : conflicted ? (
        <ConflictPanel draft={draft} server={server} />
      ) : (
        <Refusal error={draft.error} />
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
          <Button type="submit" variant="primary" size="sm" disabled={!enabled} aria-busy={draft.saving || undefined}>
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

/** The Tasks screen's create form: a title and the three fields people set first. */
export function NewTaskForm({
  onClose,
  onCreated,
  prefill = NO_PREFILL,
}: {
  onClose: () => void;
  onCreated?: (shortId: number) => void;
  /** A project and tags taken from the filter in view (D307). */
  prefill?: Prefill;
}) {
  const { store } = useStore();
  const [values, setValues] = useState({
    title: '',
    project: prefill.project ?? '',
    priority: '',
    due: '',
    tags: prefill.tags.map((tag) => `+${tag}`).join(' '),
  });
  const { busy, error, run } = useWrite('new', 'task');
  const projects = useProjectNames(values.project);

  async function onSubmit(event: FormEvent): Promise<void> {
    event.preventDefault();
    if (values.title.trim() === '' || busy) return;
    const fields: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(values)) {
      if (key !== 'tags' && value.trim() !== '') fields[key] = value.trim();
    }
    const tags = splitTags(values.tags);
    if (tags.length > 0) fields['tags'] = tags;
    let created = 0;
    if (await run(async () => void (created = (await store.task.create(fields)).short_id))) {
      onClose();
      setSelection(created);
      onCreated?.(created);
    }
  }

  const change = (key: keyof typeof values) => (event: { target: { value: string } }) =>
    setValues({ ...values, [key]: event.target.value });

  return (
    <form className="new-task" aria-label="New task" onSubmit={(event) => void onSubmit(event)}>
      <Field label="Title">
        <input type="text" value={values.title} autoComplete="off" autoFocus onChange={change('title')} />
      </Field>
      <Field label="Project">
        <select value={values.project} onChange={change('project')}>
          <option value="">Default</option>
          {projects.map((name) => (
            <option key={name} value={name}>
              {name}
            </option>
          ))}
        </select>
      </Field>
      <Field label="Priority">
        <select value={values.priority} onChange={change('priority')}>
          {PRIORITIES.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
      </Field>
      <Field label="Due" hint={DATE_HINT}>
        <input type="text" value={values.due} autoComplete="off" onChange={change('due')} />
      </Field>
      <Field label="Tags">
        <input type="text" value={values.tags} autoComplete="off" placeholder="+tag" onChange={change('tags')} />
      </Field>
      <div className="edit-buttons">
        <Button type="submit" variant="primary" size="sm" loading={busy} disabled={values.title.trim() === ''}>
          Create
        </Button>
        <Button size="sm" variant="ghost" onClick={onClose}>
          Cancel
        </Button>
      </div>
      <Refusal error={error} />
    </form>
  );
}
