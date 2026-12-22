import type { FormEvent } from 'react';

import { useStore } from '../state/store';
import { Button, Field } from '../ui/primitives';
import { Refusal } from './paneParts';
import { useForm } from './paneWrites';
import { ProjectOptions } from './ProjectOptions';
import { StandingField } from './StandingField';
import { WriteButton } from './WriteButton';

/** Whom the form for a new document belongs to. */
export const MEMORY_DOC = 'memory-document';

/** `onAdded` hears whether more was typed since: that is the next document. */
export function AddDocForm({ onAdded, onCancel }: { onAdded: (more: boolean) => void; onCancel: () => void }) {
  const { store } = useStore();
  const form = useForm(MEMORY_DOC, 'a memory document', { title: '', body: '', project: '', standing: '' }, { verbatim: ['body'] });
  const { values, type, busy, error } = form;
  const { title, body, project, standing } = values;

  async function onSubmit(event: FormEvent): Promise<void> {
    event.preventDefault();
    if (title.trim() === '' || body.trim() === '') return;
    const fields = { title: title.trim(), body, ...(project !== '' ? { project } : {}), standing: standing !== '' };
    if (await form.run(async () => void (await store.openMemory.add(fields)))) onAdded(form.isTyped());
  }

  function cancel(): void {
    form.drop();
    onCancel();
  }

  return (
    <form className="memory-add-form" onSubmit={(event) => void onSubmit(event)}>
      <Field label="Title">
        <input type="text" value={title} onChange={(event) => type('title', event.target.value)} />
      </Field>
      <Field label="Body">
        <textarea rows={4} value={body} onChange={(event) => type('body', event.target.value)} />
      </Field>
      <Field label="Project" hint="Leave blank for global knowledge">
        <select value={project} onChange={(event) => type('project', event.target.value)}>
          <option value="">Unscoped</option>
          <ProjectOptions />
        </select>
      </Field>
      <StandingField project={project} checked={standing !== ''} onChange={(checked) => type('standing', checked ? 'yes' : '')} />
      <div className="memory-add-actions">
        <WriteButton size="sm" type="submit" loading={busy} disabled={title.trim() === '' || body.trim() === ''}>
          Add document
        </WriteButton>
        <Button size="sm" variant="ghost" onClick={cancel} type="button">
          Cancel
        </Button>
      </div>
      <Refusal error={error} />
    </form>
  );
}
