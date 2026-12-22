import { useState } from 'react';
import type { FormEvent } from 'react';

import { useConnection } from '../api';
import { toApiError } from '../api/envelope';
import type { ApiError } from '../api/envelope';
import type { MemoryDoc } from '../api/types';
import { useStore } from '../state/store';
import { Button } from '../ui/primitives';
import { FolderField } from './FolderField';
import { Refusal } from './paneParts';
import { useWrites } from './paneWrites';

/** What was found, of which revision and in which folder: it says nothing of any other. */
interface Checked {
  rev: number;
  folder: string;
  gone: string[];
}

function useCheck(doc: MemoryDoc) {
  const { client } = useConnection();
  const [checked, setChecked] = useState<Checked | null>(null);
  const [error, setError] = useState<ApiError | null>(null);
  const [busy, setBusy] = useState(false);
  async function check(folder: string): Promise<void> {
    setBusy(true);
    setError(null);
    setChecked(null);
    try {
      const now = await client.request<Pick<MemoryDoc, '_rev'> & { stale_refs?: string[] | null }>('memory.get', { id: doc.id, workdir: folder });
      setChecked({ rev: now._rev, folder, gone: now.stale_refs ?? [] });
    } catch (err) {
      setError(toApiError(err));
    } finally {
      setBusy(false);
    }
  }
  return { checked: checked?.rev === doc._rev ? checked : null, error, busy, check };
}

function Found({ folder, gone }: Checked) {
  if (gone.length === 0) {
    return (
      <p>
        No missing name was found in <span className="mono">{folder}</span>. That does not prove that all are there. Only a document of that repository is
        checked: the one its source names, or without one its project. A path is left out when its first folder is gone too.
      </p>
    );
  }
  return (
    <>
      <p>
        {gone.length === 1 ? 'This name is' : `These ${gone.length} names are`} in the document and not in <span className="mono">{folder}</span>:
      </p>
      <ul className="memory-names">
        {gone.map((name) => (
          <li key={name} className="mono">
            {name}
          </li>
        ))}
      </ul>
    </>
  );
}

/**
 * The files and names a doc speaks of that its repository no longer has
 * (D235). Where that repository is, is nowhere in the store: the reader names
 * it, and it stays filled in for the next doc.
 */
export function DocReferences({ doc }: { doc: MemoryDoc }) {
  const { state, store } = useStore();
  const { offers, can } = useWrites();
  const { checked, error, busy, check } = useCheck(doc);
  const { checkout } = state.memoryFiles;
  if (!offers('memory.get', 'workdir')) return null;
  function onSubmit(event: FormEvent): void {
    event.preventDefault();
    void check(checkout.trim());
  }
  return (
    <section className="inspector-section" aria-labelledby="memory-references">
      <h3 id="memory-references">Stale references</h3>
      <form className="memory-check" onSubmit={onSubmit}>
        <FolderField
          label="Folder of the repository"
          hint="The whole path. Finds the files and names in this document that are gone from it."
          value={checkout}
          onChange={(path) => store.openMemory.files({ checkout: path })}
        />
        <Button size="sm" type="submit" loading={busy} disabled={checkout.trim() === '' || !can('memory.get', 'workdir')}>
          Check
        </Button>
      </form>
      <div role="status">{checked !== null && <Found {...checked} />}</div>
      <Refusal error={error} />
    </section>
  );
}
