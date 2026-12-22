import { useRef, useState } from 'react';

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
  const field = useRef<HTMLInputElement>(null);
  const button = useRef<HTMLButtonElement>(null);
  async function choose(): Promise<void> {
    // Not disabled meanwhile: a button that is would lose the focus the reader comes back to.
    if (choosing) return;
    setChoosing(true);
    setFailed(undefined);
    try {
      const path = await pickFolder();
      if (path !== null) onChange(path);
      (path === null ? button : field).current?.focus();
    } catch (err) {
      setFailed(`The folder dialog could not be opened: ${String(err)}. Type the path instead.`);
      field.current?.focus();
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
        <input ref={field} type="text" value={value} autoComplete="off" spellCheck={false} onChange={(event) => write(event.target.value)} />
      </Field>
      {isTauri() && (
        <Button size="sm" buttonRef={button} aria-busy={choosing || undefined} onClick={() => void choose()}>
          Choose folder…
        </Button>
      )}
    </div>
  );
}
