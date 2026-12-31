import { useEffect, useRef } from 'react';
import type { FormEvent } from 'react';

import { useConnection } from '../api';
import type { ApiError } from '../api/envelope';
import { defaultOf, writeProject } from '../state/projects';
import { useStore } from '../state/store';
import { Button, Field } from '../ui/primitives';
import { inlineKeys } from './paneFocus';
import { NotTaken, Refusal } from './paneParts';
import { useForm, useWrites } from './paneWrites';
import { createdLine } from './projectWords';
import type { Created } from './projectWords';

/** Whom the form belongs to while there is no project yet. */
export const NEW_PROJECT = 'new-project';

/** What the engine refuses of a project is its name: it is taken, or it is not one. */
const isOfName = (error: ApiError | null): boolean => error?.code === 'conflict' || error?.code === 'bad_request';

export interface NewProjectFormProps {
  /** Opened by a press, so it takes the focus; one that was found half typed does not. */
  byHand: boolean;
  /** `within`: the focus was in the form that goes. */
  onClose: (within: boolean) => void;
  onCreated: (said: string) => void;
}

/** What is typed, and the write that makes the project of it. */
function useNewProject({ onClose, onCreated }: NewProjectFormProps) {
  const { store } = useStore();
  const { client } = useConnection();
  const form = useRef<HTMLFormElement>(null);
  const name = useRef<HTMLInputElement>(null);
  const { values, type, drop, isTyped, busy, error, sent, clear, run } = useForm(NEW_PROJECT, 'a new project', { name: '', description: '' });
  const hasFocus = () => form.current?.contains(document.activeElement) === true;

  async function onSubmit(event: FormEvent): Promise<void> {
    event.preventDefault();
    if (busy) return;
    const description = values.description.trim();
    // An empty name goes too: what a name has to be is for the engine to say.
    const fields = { name: values.name.trim(), ...(description === '' ? {} : { description }) };
    const from = document.activeElement;
    const made = await run(async () => {
      const { answer, holds } = await writeProject<Created>({ client, store }, 'project.create', fields);
      if (holds((now, all) => !now.archived && defaultOf(all) === (answer.default ? answer.name : answer.current_default))) onCreated(createdLine(answer));
    });
    // Closed or left meanwhile: there is nothing here to put right.
    if (form.current === null) return;
    // What was typed since is the next project, or the refused one again: the form stays with it.
    if (made && !isTyped()) onClose(hasFocus());
    // Refused goes to the name, unless the reader went on: to another field, or to another name.
    else if (!made && document.activeElement === from && name.current?.value.trim() === fields.name) name.current.focus();
  }
  // A refusal of a name stands at the field while that name is in it, and goes when it is changed there.
  const atName = isOfName(error) && sent['name']?.trim() === values.name.trim();
  function onName(value: string): void {
    if (atName) clear();
    type('name', value);
  }
  function onCancel(): void {
    drop();
    onClose(true);
  }
  return { form, name, values, type, busy, error, atName, refused: sent['name']?.trim() ?? '', onName, onSubmit, onCancel };
}

export function NewProjectForm(props: NewProjectFormProps) {
  const { form, name, values, type, busy, error, atName, refused, onName, onSubmit, onCancel } = useNewProject(props);
  const { can } = useWrites();
  const { byHand, onClose } = props;
  useEffect(() => {
    if (byHand) name.current?.focus();
  }, [byHand, name]);
  return (
    <form
      ref={form}
      className="new-task"
      aria-label="New project"
      onSubmit={(event) => void onSubmit(event)}
      onKeyDown={inlineKeys(() => onClose(true))}
    >
      {/* Said when it comes, also when the focus is in the field already. */}
      <div aria-live="polite">
        <Field label="Name" error={atName ? error?.message : undefined}>
          <input ref={name} type="text" value={values.name} autoComplete="off" spellCheck={false} onChange={(event) => onName(event.target.value)} />
        </Field>
      </div>
      <Field label="Description" hint="Optional">
        <input type="text" value={values.description} autoComplete="off" onChange={(event) => type('description', event.target.value)} />
      </Field>
      <div className="edit-buttons">
        <Button type="submit" variant="primary" size="sm" disabled={!can('project.create')} aria-busy={busy || undefined}>
          Create project
        </Button>
        <Button size="sm" variant="ghost" onClick={onCancel}>
          Cancel
        </Button>
      </div>
      <NotTaken method="project.create" />
      {!atName && <Refusal error={error}>{isOfName(error) ? <p>{refused === '' ? 'A project without a name' : `“${refused}”`} was not created.</p> : undefined}</Refusal>}
    </form>
  );
}
