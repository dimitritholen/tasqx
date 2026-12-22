import { EDIT_LABELS } from '../state/edit';
import type { EditField } from '../state/edit';
import { liveProjects } from '../state/projects';
import { useStore } from '../state/store';
import { Field } from '../ui/primitives';

/** The inputs a task's fields are typed in, and what they can be. */

export const DATE_HINT = 'today, fri, +3d, 2026-10-12';

export const PRIORITIES = [
  { value: '', label: 'None' },
  { value: 'H', label: 'H' },
  { value: 'M', label: 'M' },
  { value: 'L', label: 'L' },
];

/** The project names to choose from, plus the current one if it is archived or unknown. */
export function useProjectNames(current: string): string[] {
  const { state } = useStore();
  const names = liveProjects(state.projects.data).map((project) => project.name);
  return current === '' || names.includes(current) ? names : [current, ...names];
}

export interface FieldInputProps {
  field: EditField;
  value: string;
  readOnly: boolean;
  onChange: (value: string) => void;
}

export function FieldInput({ field, value, readOnly, onChange }: FieldInputProps) {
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
