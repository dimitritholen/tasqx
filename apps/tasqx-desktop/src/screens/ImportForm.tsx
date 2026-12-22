import { useEffect, useRef } from 'react';
import type { FormEvent } from 'react';

import type { ApiError } from '../api/envelope';
import { failedFiles, plainPath } from '../state/memoryFiles';
import { useStore } from '../state/store';
import { Button, Field } from '../ui/primitives';
import { FolderField } from './FolderField';
import { Some } from './MemoryFilesDone';
import { inlineKeys } from './paneFocus';
import { NotTaken, Refusal } from './paneParts';
import { useForm, useWrites } from './paneWrites';
import { ProjectOptions } from './ProjectOptions';
import { WriteButton } from './WriteButton';

/** Whom the form for an import belongs to: its method, the name one that got no answer is kept under. */
export const MEMORY_IMPORT = 'memory.import';

/** Nothing of a refused import is stored, and the files it names are the ones to look at. */
function NotImported({ error }: { error: ApiError | null }) {
  const failed = failedFiles(error);
  if (failed.length === 0) return <Refusal error={error} />;
  return (
    <Refusal error={null}>
      <p>{`Nothing was imported, because of ${failed.length === 1 ? 'this file' : `these ${failed.length} files`}:`}</p>
      <Some of={failed} row={({ path, reason }) => <li key={path}>{`${plainPath(path)}: ${reason}`}</li>} />
    </Refusal>
  );
}

/** Imports a folder of markdown that the daemon reads itself (D357). */
export function ImportForm({ byHand, onClose }: { byHand: boolean; onClose: () => void }) {
  const { store } = useStore();
  const { can } = useWrites();
  const { values, type, drop, isTyped, busy, error, run } = useForm(MEMORY_IMPORT, 'a folder to import', { path: '', project: '' });
  const form = useRef<HTMLFormElement>(null);
  const path = values.path.trim();
  useEffect(() => {
    if (byHand) form.current?.querySelector('input')?.focus();
  }, [byHand]);

  async function onSubmit(event: FormEvent): Promise<void> {
    event.preventDefault();
    if (path === '' || busy) return;
    if ((await run(() => store.openMemory.importPath(path, values.project))) && !isTyped()) onClose();
  }

  return (
    <form ref={form} className="memory-add-form" aria-label="Import files" onKeyDown={inlineKeys(onClose)} onSubmit={(event) => void onSubmit(event)}>
      <FolderField
        label="Folder or .md file"
        hint="The whole path. Each .md file in the folder becomes a document; folders inside it are not read."
        value={values.path}
        onChange={(value) => type('path', value)}
      />
      <Field label="Project" hint="Without one, a new document is for every project and a known one keeps its own">
        <select value={values.project} onChange={(event) => type('project', event.target.value)}>
          <option value="">None</option>
          <ProjectOptions />
        </select>
      </Field>
      <p className="muted">A document that came from the same file before gets the text of the file. An edit made here goes with that.</p>
      <NotImported error={error} />
      <NotTaken method="memory.import" />
      <div className="memory-add-actions">
        <WriteButton size="sm" variant="primary" type="submit" loading={busy} disabled={path === '' || !can('memory.import', 'path')}>
          Import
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
