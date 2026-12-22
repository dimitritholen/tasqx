import { useEffect, useRef, useState } from 'react';
import type { FormEvent, KeyboardEvent, ReactNode, RefObject } from 'react';

import type { MemoryDoc } from '../api/types';
import { plainPath } from '../state/memoryFiles';
import { Button, Field } from '../ui/primitives';
import { FieldNotice } from './FieldNotice';
import { inlineKeys } from './paneFocus';
import { NotTaken } from './paneParts';
import { useWrites } from './paneWrites';
import { StandingField } from './StandingField';
import { StoredNow } from './StoredNow';
import { useProjectNames } from './taskFields';
import { useDocForm } from './useDocForm';
import { WriteButton } from './WriteButton';

/** What becomes of an edit of a doc that has a file: said before anyone types (D357). */
function FromFile({ path }: { path: string }) {
  return (
    <div className="edit-notice" role="note">
      <p>
        This document comes from <span className="mono">{plainPath(path)}</span>. An edit of its title or body stays until that file changes, or is
        imported again. Then the text of the file replaces it, and the edit is lost. An agent session that starts reads changed files again too.
      </p>
      <p>To keep a change, make it in the file.</p>
    </div>
  );
}

interface DocFieldsProps extends Pick<ReturnType<typeof useDocForm>, 'values' | 'type'> {
  body: RefObject<HTMLTextAreaElement | null>;
  /** What there is to say of the text, right under it. */
  children: ReactNode;
}

function DocFields({ values, type, body, children }: DocFieldsProps) {
  const projects = useProjectNames(values.project);
  return (
    <>
      <Field label="Title">
        <input type="text" value={values.title} onChange={(event) => type('title', event.target.value)} />
      </Field>
      <Field label="Body">
        <textarea ref={body} rows={10} value={values.body} onChange={(event) => type('body', event.target.value)} />
      </Field>
      {children}
      <Field label="Project" hint="Unscoped is for every project">
        <select value={values.project} onChange={(event) => type('project', event.target.value)}>
          <option value="">Unscoped</option>
          {projects.map((name) => (
            <option key={name}>{name}</option>
          ))}
        </select>
      </Field>
      <StandingField project={values.project} checked={values.standing !== ''} onChange={(checked) => type('standing', checked ? 'yes' : '')} />
    </>
  );
}

interface DocFormProps {
  doc: MemoryDoc;
  /** Opened by a press, so it takes the focus; one that was found half typed does not. */
  byHand: boolean;
  onClose: () => void;
  onSaved: (said: string) => void;
}

export function DocForm({ doc, byHand, onClose, onSaved }: DocFormProps) {
  const { values, type, drop, isTyped, busy, error, changes, save, reading } = useDocForm(doc);
  const { can } = useWrites();
  // Once it moved, what is stored stays to be read beside the edit, also after the yes to it.
  const [openedOn] = useState(reading.rev);
  const form = useRef<HTMLFormElement>(null);
  const body = useRef<HTMLTextAreaElement>(null);
  const isWhole = values.title.trim() !== '' && values.body.trim() !== '';
  const ready = isWhole && Object.keys(changes).length > 0 && !reading.changed && can('memory.update');
  useEffect(() => {
    if (byHand) form.current?.querySelector('input')?.focus();
  }, [byHand]);

  async function submit(): Promise<void> {
    if (!ready || busy) return;
    const warnings = await save();
    if (warnings === null) return;
    onSaved(['Saved.', ...warnings].join(' '));
    // What was typed while it was out is the next change: the form stays with it.
    if (!isTyped()) onClose();
  }
  function onKeyDown(event: KeyboardEvent): void {
    if (event.key === 'Enter' && (event.ctrlKey || event.metaKey) && !event.repeat) void submit();
    inlineKeys(onClose)(event);
  }

  return (
    <form
      ref={form}
      className="memory-note-form"
      aria-label={`Edit ${doc.title}`}
      onKeyDown={onKeyDown}
      onSubmit={(event: FormEvent) => {
        event.preventDefault();
        void submit();
      }}
    >
      {doc.origin_path != null && <FromFile path={doc.origin_path} />}
      <DocFields values={values} type={type} body={body}>
        <FieldNotice field={body} error={error} reading={reading}>
          <p className="muted">What you typed is still in the form, and nothing is saved.</p>
          <StoredNow doc={doc} />
        </FieldNotice>
        {!reading.changed && openedOn !== doc._rev && <StoredNow doc={doc} />}
      </DocFields>
      <NotTaken method="memory.update" />
      <div className="memory-add-actions">
        <WriteButton size="sm" variant="primary" type="submit" aria-busy={busy || undefined} disabled={!ready}>
          Save
        </WriteButton>
        <Button
          size="sm"
          variant="ghost"
          onClick={() => {
            drop();
            onClose();
          }}
        >
          Cancel
        </Button>
      </div>
    </form>
  );
}
