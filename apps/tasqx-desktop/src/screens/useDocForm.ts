import { useState } from 'react';

import { ApiError } from '../api/envelope';
import type { MemoryDoc } from '../api/types';
import type { FormDraft } from '../state/forms';
import type { DocFields } from '../state/openMemory';
import { FORM, paneKey } from '../state/paneFields';
import { useStore } from '../state/store';
import { excerpt } from './paneNames';
import { useForm } from './paneWrites';

/** An edit of a stored doc: only what was typed in differs from the doc, and it is held to the revision that was read. */

export type DocField = 'title' | 'body' | 'project' | 'standing';
type Values = Record<DocField, string>;

const LABELS: Record<DocField, string> = { title: 'Title', body: 'Body', project: 'Project', standing: 'Standing' };

const storedIn = ({ title, body, project, standing }: MemoryDoc): Values => ({ title, body, project: project ?? '', standing: standing ? 'yes' : '' });

/** A text field gives back every line end as one character, whatever is stored. */
const sameLines = (one: string, other: string): boolean => one.replaceAll('\r\n', '\n') === other.replaceAll('\r\n', '\n');

/** The fields someone typed in, of what is kept for this doc. */
const typedIn = (draft: FormDraft | undefined): Partial<Values> =>
  Object.fromEntries(Object.keys(draft?.edits ?? {}).map((field) => [field, draft!.values[field]!]));

/** What a save would send: the fields that say something else than the doc does. */
function changesTo(doc: MemoryDoc, values: Values): Partial<DocFields> {
  const stored = storedIn(doc);
  return {
    ...(values.title.trim() === stored.title.trim() ? {} : { title: values.title.trim() }),
    ...(sameLines(values.body, stored.body) ? {} : { body: values.body }),
    ...(values.project === stored.project ? {} : { project: values.project || null }),
    ...(values.standing === stored.standing ? {} : { standing: values.standing !== '' }),
  };
}

/** What is still typed for a doc, in words, for when the doc is gone. */
export function leftOf(draft: FormDraft | undefined): string {
  const typed = Object.entries(typedIn(draft)) as [DocField, string][];
  return typed.map(([field, value]) => `${LABELS[field]}: ${value || '(none)'}`).join('\n');
}

export const draftOf = (forms: Record<string, FormDraft>, doc: string): FormDraft | undefined => forms[paneKey(doc, FORM)];

/**
 * The fields nobody typed in follow the doc; the rest keep what was typed. A
 * doc that changed since it was read is not written over: nothing is sent
 * until its reader says they read it as it is now (D353).
 */
export function useDocForm(doc: MemoryDoc) {
  const { state, store } = useStore();
  const draft = draftOf(state.forms, doc.id);
  const [opened, setOpened] = useState(draft?.rev ?? doc._rev);
  const stored = storedIn(doc);
  const form = useForm(doc.id, `changes to “${excerpt(doc.title)}”`, stored, { verbatim: ['body'], rev: opened });
  const values: Values = { ...stored, ...typedIn(draft) };
  const rev = draft?.rev ?? opened;
  const changes = changesTo(doc, values);
  // While our own save is out, a newer revision can be what it did.
  const changed = !form.busy && rev !== doc._rev;

  function readAs(next: number, blank: Values): void {
    setOpened(next);
    store.fields.rebaseForm(doc.id, { rev: next, blank });
  }

  /** Answers what the daemon had to say of it, or null when it was not saved. */
  async function save(): Promise<string[] | null> {
    let warnings: string[] = [];
    const isSaved = await form.run(async () => {
      if (changed) throw new ApiError('conflict', 'It changed while you were editing, so nothing was saved.');
      const answer = await store.openMemory.change(doc.id, rev, changes);
      warnings = answer.warnings ?? [];
      readAs(answer._rev, values);
    });
    return isSaved ? warnings : null;
  }

  return {
    ...form,
    values,
    changes,
    save,
    /** Whether the doc moved on since this form was opened, read again or not. */
    reading: {
      rev,
      changed,
      readAgain: () => {
        form.clear();
        readAs(doc._rev, stored);
      },
    },
  };
}
