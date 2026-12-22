import { useStore } from '../state/store';
import { Button } from '../ui/primitives';
import { AddDocForm, MEMORY_DOC } from './AddDocForm';
import { ImportForm, MEMORY_IMPORT } from './ImportForm';
import { MemoryFilesDone } from './MemoryFilesDone';
import { useDisclosure } from './paneFocus';
import { Refusal } from './paneParts';
import { useWrite, useWrites } from './paneWrites';

/** Add a document, import files and read changed ones again. `onChanged` asks for the list again. */
export function MemoryActions({ onChanged }: { onChanged: () => void }) {
  const { store } = useStore();
  const { offers, can } = useWrites();
  const adding = useDisclosure(store.fields.hasForm(MEMORY_DOC));
  const importing = useDisclosure(store.fields.hasForm(MEMORY_IMPORT));
  const refresh = useWrite('memory.refresh', 'all');
  function onAdded(more: boolean): void {
    if (!more) adding.close();
    onChanged();
  }
  return (
    <>
      <div className="edit-buttons">
        {!adding.open && (
          <Button size="sm" onClick={() => adding.toggle()}>
            Add document
          </Button>
        )}
        {offers('memory.import', 'path') && (
          <Button size="sm" aria-expanded={importing.open} disabled={!can('memory.import', 'path')} onClick={importing.toggle}>
            Import files
          </Button>
        )}
        {offers('memory.refresh') && (
          <Button size="sm" aria-busy={refresh.busy || undefined} disabled={!can('memory.refresh')} onClick={() => void refresh.run(() => store.openMemory.refreshAll())}>
            Refresh from files
          </Button>
        )}
      </div>
      <Refusal error={refresh.error} />
      {importing.open && <ImportForm byHand={importing.byHand} onClose={importing.close} />}
      {adding.open && <AddDocForm onAdded={onAdded} onCancel={adding.close} />}
      <MemoryFilesDone />
    </>
  );
}
