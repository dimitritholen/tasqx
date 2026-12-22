import { useState } from 'react';

import type { MemoryDoc } from '../api/types';
import { plainPath, refreshedOne } from '../state/memoryFiles';
import { relativeTime } from '../state/relative';
import { useStore } from '../state/store';
import { Pill } from '../ui/primitives';
import { useListFocus } from '../ui/useListFocus';
import { BackLinks } from './BackLinks';
import { DocForm } from './DocForm';
import { DocReferences } from './DocReferences';
import { LeftText } from './LeftText';
import { useDisclosure } from './paneFocus';
import type { Disclosure } from './paneFocus';
import { excerpt } from './paneNames';
import { Refusal } from './paneParts';
import { useWrite, useWrites } from './paneWrites';
import { RemoveConfirm } from './RemoveConfirm';
import { draftOf, leftOf } from './useDocForm';
import { useRemoval } from './useRemoval';
import { WriteButton } from './WriteButton';

/** One doc of the Memory Explorer, whole (`memory.get`), and what can be done with it. Its body is text, never markup. */

function DocFacts({ doc }: { doc: MemoryDoc }) {
  return (
    <dl className="inspector-fields">
      <dt className="field-label">Source</dt>
      <dd className="inspector-value mono">{doc.source ?? '—'}</dd>
      {doc.origin_path != null && (
        <>
          <dt className="field-label">File</dt>
          <dd className="inspector-value mono">{plainPath(doc.origin_path)}</dd>
        </>
      )}
      <dt className="field-label">Created</dt>
      <dd className="inspector-value" title={relativeTime(doc.created).absolute}>
        {relativeTime(doc.created).relative}
      </dd>
      <dt className="field-label">Modified</dt>
      <dd className="inspector-value" title={relativeTime(doc.modified).absolute}>
        {relativeTime(doc.modified).relative}
      </dd>
      <dt className="field-label">Revision</dt>
      <dd className="inspector-value mono">{doc._rev}</dd>
    </dl>
  );
}

/** Edit, and for a doc that came from a file, take its text from there again. */
function DocActions({ doc, editing, say }: { doc: MemoryDoc; editing: Disclosure; say: (said: string) => void }) {
  const { store } = useStore();
  const { offers, can } = useWrites();
  const { busy, error, run } = useWrite(doc.id, 'refresh');
  const hasFile = doc.origin_path != null && offers('memory.refresh', 'id');
  return (
    <>
      <div className="edit-buttons">
        {offers('memory.update') && (
          <WriteButton
            size="sm"
            aria-expanded={editing.open}
            disabled={!can('memory.update')}
            onClick={(press) => {
              say('');
              editing.toggle(press);
            }}
          >
            Edit
          </WriteButton>
        )}
        {hasFile && (
          <WriteButton size="sm" aria-busy={busy || undefined} disabled={!can('memory.refresh', 'id')} onClick={() => void run(async () => say(refreshedOne(await store.openMemory.refreshDoc(doc.id))))}>
            Refresh from its file
          </WriteButton>
        )}
      </div>
      <Refusal error={error} />
    </>
  );
}

/** A doc that is gone takes no changes: what was typed is the reader's to copy or let go (D329). */
function GoneDoc({ doc }: { doc: MemoryDoc }) {
  const { state, store } = useStore();
  const typed = leftOf(draftOf(state.forms, doc.id));
  const name = `changes to “${excerpt(doc.title)}”`;
  return (
    <>
      <p role="status">This document is gone: it was removed elsewhere. This is how it was last read.</p>
      {typed !== '' && <LeftText name={name} said={`These were ${name}, which is gone.`} text={typed} onDiscard={() => store.fields.discard(doc.id, 'form')} />}
    </>
  );
}

function Body({ doc }: { doc: MemoryDoc }) {
  return (
    <section className="inspector-section" aria-labelledby="memory-body">
      <h3 id="memory-body">Body</h3>
      {/* Untrusted text, never HTML: the same rule TaskInspector's notes follow. */}
      <p className="note-body">{doc.body}</p>
    </section>
  );
}

/** The doc to read, or the form that changes it. */
function DocText({ doc }: { doc: MemoryDoc }) {
  const { state } = useStore();
  const editing = useDisclosure(draftOf(state.forms, doc.id) !== undefined);
  const [said, say] = useState('');
  return (
    <>
      <DocActions doc={doc} editing={editing} say={say} />
      <p className="pane-said" role="status">
        {said}
      </p>
      {editing.open ? (
        <DocForm doc={doc} byHand={editing.byHand} onClose={editing.close} onSaved={say} />
      ) : (
        <>
          <Body doc={doc} />
          <DocReferences doc={doc} />
        </>
      )}
    </>
  );
}

export function DocInspector({ onChanged }: { onChanged: () => void }) {
  const { state, store } = useStore();
  const { removing, refused, remove } = useRemoval(onChanged);
  const { list, ...focus } = useListFocus<HTMLDivElement>();
  const { doc, links, gone } = state.memoryDetail.data;
  if (doc === null) return null;
  const isGone = gone === true;

  return (
    <div className="inspector-panel" ref={list} tabIndex={-1} {...focus}>
      <header className="inspector-header">
        <h2 className="inspector-title">{doc.title}</h2>
        <div className="inspector-badges">
          {doc.standing && <Pill status="warning">standing</Pill>}
          {doc.project !== null && <Pill status="pending">{doc.project}</Pill>}
        </div>
      </header>
      <DocFacts doc={doc} />
      {isGone ? <GoneDoc doc={doc} /> : <DocText key={doc.id} doc={doc} />}
      {isGone && <Body doc={doc} />}
      <BackLinks links={links} />
      {!isGone && <RemoveConfirm label="Remove document" busy={removing !== null} onConfirm={() => void remove(doc.id, () => store.openMemory.remove(doc.id))} />}
      <Refusal error={refused} />
    </div>
  );
}
