import { nextEdit } from './paneFields';

/**
 * A form outside the task pane, kept as the pane keeps its fields (D329): in
 * the store until it is sent or dropped, and by what each edit was, so that
 * what is typed while a write is out is not cleared with what it sent.
 */
export interface FormDraft {
  /** What it makes, in words: the question before the window closes names it so. */
  name: string;
  /** What it held before anything was typed. */
  blank: Record<string, string>;
  values: Record<string, string>;
  /** The last edit of each field that is still to be sent, by `nextEdit`. */
  edits: Record<string, number>;
  /** The edit that last emptied each field: what is typed after it is begun anew. */
  emptied?: Record<string, number>;
  /** The fields that are stored as typed, whitespace and all; the rest are trimmed. */
  verbatim?: string[];
  /** For changes to something stored: the revision their writer had read. `blank` is what it held then. */
  rev?: number;
}

/** Whether a field holds the same in both, as it would be stored. */
export const sameIn = (form: Pick<FormDraft, 'verbatim'>, field: string, one: string, other: string | undefined): boolean =>
  other !== undefined && (form.verbatim?.includes(field) === true ? one === other : one.trim() === other.trim());

export function typedIn(form: FormDraft, field: string, value: string): FormDraft {
  const edit = nextEdit();
  const emptied = value === '' ? { ...form.emptied, [field]: edit } : form.emptied;
  return { ...form, values: { ...form.values, [field]: value }, edits: { ...form.edits, [field]: edit }, emptied };
}

/**
 * The form once `sent` has landed: what was typed since, or null with nothing
 * typed since. A field only typed away from what was sent and back is what
 * landed; one emptied since and filled again is begun anew, whatever it says,
 * as in the pane (D329).
 */
export function typedSince(now: FormDraft, sent: FormDraft): FormDraft | null {
  const anew = (field: string) => (now.emptied?.[field] ?? 0) > (sent.edits[field] ?? 0);
  const since = Object.keys(now.edits).filter(
    (field) => now.edits[field] !== sent.edits[field] && (anew(field) || !sameIn(now, field, now.values[field]!, sent.values[field])),
  );
  if (since.length === 0) return null;
  const only = <T>(of: Record<string, T>) => Object.fromEntries(since.map((field) => [field, of[field]!]));
  return { ...now, values: { ...now.blank, ...only(now.values) }, edits: only(now.edits) };
}
