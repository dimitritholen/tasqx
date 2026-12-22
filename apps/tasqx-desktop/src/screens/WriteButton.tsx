import type { ComponentProps } from 'react';

import { Button } from '../ui/primitives';
import { useWrites } from './paneWrites';

/**
 * A button that changes the store, or opens what does (#127). While the view
 * is not live it is disabled and has no handler, so neither a press nor the
 * accessibility tree gets to the write. `useWrite` refuses for a form, which
 * can be sent without its button, and the client for all that is left.
 */
export function WriteButton({ disabled = false, onClick, title, ...rest }: ComponentProps<typeof Button>) {
  const { writable, paused } = useWrites();
  return <Button {...rest} title={writable ? title : paused} disabled={!writable || disabled} onClick={writable ? onClick : undefined} />;
}
