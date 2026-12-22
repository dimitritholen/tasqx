import type { MemoryDoc } from '../api/types';

/** A doc as it is stored, whole: what its reader is asked to have read before their edit goes over it (D357). Text, never markup. */
export function StoredNow({ doc }: { doc: MemoryDoc }) {
  return (
    <section className="stored-now" aria-label="Stored now">
      <h3>Stored now</h3>
      <dl className="inspector-fields">
        <dt className="field-label">Title</dt>
        <dd className="inspector-value">{doc.title}</dd>
        <dt className="field-label">Project</dt>
        <dd className="inspector-value">{doc.project ?? 'Unscoped'}</dd>
        <dt className="field-label">Standing</dt>
        <dd className="inspector-value">{doc.standing ? 'Yes' : 'No'}</dd>
      </dl>
      <p className="note-body">{doc.body}</p>
    </section>
  );
}
