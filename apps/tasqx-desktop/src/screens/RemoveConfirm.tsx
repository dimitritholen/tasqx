import { useState } from 'react';

import { Button } from '../ui/primitives';
import { WriteButton } from './WriteButton';

/**
 * Two-step remove, in-app: a WKWebView/WebView2 without the Tauri dialog
 * plugin does not reliably show `window.confirm` (silently `false` on
 * macOS), so the confirmation is a second inline state rather than a native
 * dialog. Escape backs out; the Cancel button takes focus the moment the
 * prompt appears, so a stray second Enter cannot land on Confirm. `local`: it
 * is a file of this app, which goes without the daemon.
 */
export function RemoveConfirm({ label, busy = false, local = false, onConfirm }: { label: string; busy?: boolean; local?: boolean; onConfirm: () => void }) {
  const Press = local ? Button : WriteButton;
  const [confirming, setConfirming] = useState(false);

  if (!confirming) {
    return (
      <Press variant="danger" size="sm" onClick={() => setConfirming(true)}>
        {label}
      </Press>
    );
  }

  return (
    <span
      className="remove-confirm"
      onKeyDown={(event) => {
        if (event.key === 'Escape') {
          event.preventDefault();
          setConfirming(false);
        }
      }}
    >
      <span className="remove-confirm-prompt">Remove permanently?</span>
      <Press
        variant="danger"
        size="sm"
        loading={busy}
        onClick={() => {
          setConfirming(false);
          onConfirm();
        }}
      >
        Confirm
      </Press>
      {/* Mounts fresh each time the prompt opens, so autoFocus lands every time. */}
      <Button variant="ghost" size="sm" autoFocus onClick={() => setConfirming(false)}>
        Cancel
      </Button>
    </span>
  );
}
