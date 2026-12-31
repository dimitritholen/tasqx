import { useMemo } from 'react';
import type { FormEvent } from 'react';

import { BULK, changesOf, CLEARED, NONE, quoted, tickedTags, UNCHANGED, unquoted } from '../state/bulkChange';
import type { BulkChange, BulkFields } from '../state/bulkChange';
import type { Picked } from '../state/selection';
import { Field } from '../ui/primitives';
import { useForm } from './paneWrites';
import { PRIORITIES, useProjectNames } from './taskFields';
import { WriteButton } from './WriteButton';

/** The tags that all of them have: the daemon refuses to remove one that a task does not have. */
function commonTags(rows: Picked[]): string[] {
  const [first, ...rest] = rows;
  return first === undefined ? [] : first.tags.filter((tag) => rest.every(({ tags }) => tags.includes(tag)));
}

function RemoveTags({ common, value, onChange }: { common: string[]; value: string; onChange: (value: string) => void }) {
  const chosen = tickedTags(value);
  const toggle = (tag: string) => onChange((chosen.includes(tag) ? chosen.filter((each) => each !== tag) : [...chosen, tag]).join(' '));
  return (
    <fieldset className="check-field pane-remove-tags">
      <legend className="field-label">Remove tags</legend>
      {common.map((tag) => (
        <label key={tag}>
          <input type="checkbox" checked={chosen.includes(tag)} onChange={() => toggle(tag)} /> +{tag}
        </label>
      ))}
      {common.length === 0 && <span className="field-hint">No tag is on all of them.</span>}
    </fieldset>
  );
}

/** What to change on all selected tasks. The question comes after it, so nothing is changed here. */
export function SelectionForm({ rows, onAsk }: { rows: Picked[]; onAsk: (changes: BulkChange[]) => void }) {
  const { values, type } = useForm<keyof BulkFields>(BULK, 'a change to several tasks', UNCHANGED);
  const projects = useProjectNames(values.project === NONE ? '' : unquoted(values.project));
  const common = useMemo(() => commonTags(rows), [rows]);
  const changes = changesOf(values, common);
  const due = values.due.trim();
  // As `has_sign` of the core.
  const isSigned = /(^|\s)[+-]/.test(due);
  const ready = changes.length > 0 && !isSigned;
  const change = (field: keyof BulkFields) => (event: { target: { value: string } }) => type(field, event.target.value);

  function onSubmit(event: FormEvent): void {
    event.preventDefault();
    if (ready) onAsk(changes);
  }

  return (
    <form className="pane-fields" aria-label="Change the selected tasks" data-focus-group="selection" onSubmit={onSubmit}>
      <Field label="Project">
        <select value={values.project} onChange={change('project')}>
          <option value="">Leave as it is</option>
          <option value={NONE}>{CLEARED['project']}</option>
          {projects.map((name) => (
            <option key={name} value={quoted(name)}>
              {name}
            </option>
          ))}
        </select>
      </Field>
      <Field label="Priority">
        <select value={values.priority} onChange={change('priority')}>
          <option value="">Leave as it is</option>
          {PRIORITIES.map(({ value, label }) => (
            <option key={label} value={value || NONE}>
              {value === '' ? CLEARED['priority'] : label}
            </option>
          ))}
        </select>
      </Field>
      <Field
        label="Due"
        hint="fri, 2026-10-12 — none clears it"
        error={isSigned ? `“${due}” counts from today, so all of them would get the same date. Type that date itself if you mean it.` : undefined}
      >
        <input type="text" value={values.due} autoComplete="off" onChange={change('due')} />
      </Field>
      <Field label="Add tags">
        <input type="text" value={values.add} autoComplete="off" placeholder="+tag" onChange={change('add')} />
      </Field>
      <RemoveTags common={common} value={values.remove} onChange={(value) => type('remove', value)} />
      <div className="edit-buttons">
        <WriteButton type="submit" size="sm" disabled={!ready}>
          Change…
        </WriteButton>
      </div>
    </form>
  );
}
