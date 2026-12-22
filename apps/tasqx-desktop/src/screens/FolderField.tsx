import { useState } from 'react';

import { isTauri, pickFolder } from '../platform';
import { Button, Field } from '../ui/primitives';

interface FolderFieldProps {
  label: string;
  hint: string;
  value: string;
  onChange: (path: string) => void;
}

/** A folder on this computer: typed, or in the desktop window chosen in the system's own dialog. */
export function FolderField({ label, hint, value, onChange }: FolderFieldProps) {
  const [choosing, setChoosing] = useState(false);
  const [failed, setFailed] = useState<string | undefined>();
  async function choose(): Promise<void> {
    setChoosing(true);
    setFailed(undefined);
    try {
      const path = await pickFolder();
      if (path !== null) onChange(path);
    } catch (err) {
      setFailed(`The folder dialog could not be opened: ${String(err)}. Type the path instead.`);
    } finally {
      setChoosing(false);
    }
  }
  function write(path: string): void {
    setFailed(undefined);
    onChange(path);
  }
  return (
    <div className="folder-field">
      <Field label={label} hint={hint} error={failed}>
        <input type="text" value={value} autoComplete="off" spellCheck={false} onChange={(event) => write(event.target.value)} />
      </Field>
      {isTauri() && (
        <Button size="sm" disabled={choosing} onClick={() => void choose()}>
          Choose folder…
        </Button>
      )}
    </div>
  );
}
