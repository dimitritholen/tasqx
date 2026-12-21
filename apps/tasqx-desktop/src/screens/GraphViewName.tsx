import { useState } from 'react';
import type { FormEvent } from 'react';

import { Button, Field } from '../ui/primitives';
import { useForm } from './paneWrites';

/**
 * The name typed for a graph view. `keep` is for one that is stored: that is
 * shown, and is nobody's unsaved text. `save` keeps it typed text until
 * `written` says the views file holds it, and for good when it does not.
 */
export function useViewName(): {
  name: string;
  type: (name: string) => void;
  keep: (name: string) => void;
  save: (name: string, written: () => Promise<boolean>) => void;
} {
  const [stored, setStored] = useState('');
  const { values, type, drop, run } = useForm('graph-view', 'the name of a graph view', { name: stored });
  return {
    name: values.name,
    type: (name) => type('name', name),
    keep: (name) => {
      drop();
      setStored(name);
    },
    // Shown as stored only once the views file holds it: until then it is typed text, which is its store's (D336).
    save: (name, written) => {
      void run(async () => {
        if (!(await written())) throw new Error('the views file was not written');
        setStored(name);
      });
    },
  };
}

export function ViewNameForm({ name, onType, onSave }: { name: string; onType: (name: string) => void; onSave: (event: FormEvent) => void }) {
  return (
    <form className="graph-save" onSubmit={onSave}>
      <Field label="View name">
        <input type="text" value={name} onChange={(event) => onType(event.target.value)} />
      </Field>
      <Button size="sm" type="submit" disabled={name.trim() === ''}>
        Save view
      </Button>
    </form>
  );
}
