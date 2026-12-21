import { useState } from 'react';
import type { FormEvent } from 'react';

import { useStore } from '../state/store';
import { Button, Field } from '../ui/primitives';
import { Refusal, Unanswered } from './paneParts';
import { useWrite } from './paneWrites';
import { NO_PREFILL, setSelection } from './route';
import type { Prefill } from './route';
import { DATE_HINT, PRIORITIES, useProjectNames } from './taskFields';
import { splitTags } from './TaskTags';

export interface NewTaskFormProps {
  onClose: () => void;
  onCreated?: (shortId: number) => void;
  /** A project and tags taken from the filter in view (D307). */
  prefill?: Prefill;
}

/** What is typed and the write that makes the task of it. */
function useNewTask({ onClose, onCreated, prefill = NO_PREFILL }: NewTaskFormProps) {
  const { store } = useStore();
  const [values, setValues] = useState({
    title: '',
    project: prefill.project ?? '',
    priority: '',
    due: '',
    tags: prefill.tags.map((tag) => `+${tag}`).join(' '),
  });
  const { busy, error, run } = useWrite('new', 'task');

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
  return { values, change, busy, error, onSubmit };
}

/** The Tasks screen's create form: a title and the three fields people set first. */
export function NewTaskForm(props: NewTaskFormProps) {
  const { values, change, busy, error, onSubmit } = useNewTask(props);
  const projects = useProjectNames(values.project);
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
        <Button size="sm" variant="ghost" onClick={props.onClose}>
          Cancel
        </Button>
      </div>
      <Refusal error={error} />
      <Unanswered task="new" />
    </form>
  );
}
