import { useState } from 'react';
import type { FormEvent, RefObject } from 'react';

import { splitTags } from '../state/bulkChange';
import type { Created } from '../state/openTask';
import { useStore } from '../state/store';
import { Button, Field } from '../ui/primitives';
import { Refusal } from './paneParts';
import { useForm } from './paneWrites';
import { setSelection } from './route';
import type { Prefill } from './route';
import { DATE_HINT, PRIORITIES, useProjectNames } from './taskFields';
import { WriteButton } from './WriteButton';

export interface NewTaskFormProps {
  /** `made`: it closes because its task was made, not because it was let go. */
  onClose: (made: boolean) => void;
  onCreated: (task: Created) => void;
  /** A project and tags taken from the filter in view (D307). */
  prefill: Prefill;
  /** The field that the cursor comes back to. */
  title: RefObject<HTMLInputElement | null>;
}

const blank = ({ project = '', tags }: Prefill) => ({ title: '', project, priority: '', due: '', tags: tags.map((tag) => `+${tag}`).join(' ') });

/** Whom the form belongs to while there is no task yet. */
export const NEW_TASK = 'new';

/** What is typed and the write that makes the task of it. */
function useNewTask({ onClose, onCreated, prefill }: NewTaskFormProps) {
  const { store } = useStore();
  const { values, type, drop, isTyped, busy, error, run } = useForm(NEW_TASK, 'a new task', blank(prefill));

  // Left half typed on an earlier visit: it is there again, but the reader came for the screen.
  const [resumed] = useState(isTyped);

  async function onSubmit(event: FormEvent): Promise<void> {
    event.preventDefault();
    if (values.title.trim() === '' || busy) return;
    const fields: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(values)) {
      if (key !== 'tags' && value.trim() !== '') fields[key] = value.trim();
    }
    const tags = splitTags(values.tags);
    if (tags.length > 0) fields['tags'] = tags;
    let created: Created | undefined;
    if ((await run(async () => void (created = await store.task.create(fields)))) && created !== undefined) {
      setSelection(created.short_id);
      onCreated(created);
      // What was typed since is the next task: the form stays with it, and so does the reader.
      if (isTyped()) return;
      onClose(true);
    }
  }
  const cancel = () => {
    drop();
    onClose(false);
  };

  const change = (key: keyof typeof values) => (event: { target: { value: string } }) => type(key, event.target.value);
  return { values, change, busy, error, onSubmit, cancel, resumed };
}

/** The Tasks screen's create form: a title and the three fields people set first. */
export function NewTaskForm(props: NewTaskFormProps) {
  const { title } = props;
  const { values, change, busy, error, onSubmit, cancel, resumed } = useNewTask(props);
  const projects = useProjectNames(values.project);
  return (
    <form className="new-task" aria-label="New task" onSubmit={(event) => void onSubmit(event)}>
      <Field label="Title">
        <input ref={title} type="text" value={values.title} autoComplete="off" autoFocus={!resumed} onChange={change('title')} />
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
        <WriteButton type="submit" variant="primary" size="sm" loading={busy} disabled={values.title.trim() === ''}>
          Create
        </WriteButton>
        <Button size="sm" variant="ghost" onClick={cancel}>
          Cancel
        </Button>
      </div>
      <Refusal error={error} />
    </form>
  );
}
