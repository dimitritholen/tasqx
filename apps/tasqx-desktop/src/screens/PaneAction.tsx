import { Icon } from '../ui/icons';
import type { IconName } from '../ui/icons';
import { Button } from '../ui/primitives';
import { useWrites } from './paneWrites';

export interface ActionProps {
  label: string;
  icon: IconName;
  /** Its one-key command, shown on it. */
  letter?: string;
  primary?: boolean;
  busy?: boolean;
  focus?: string;
  /** Whether the form it opens is open. */
  expanded?: boolean;
  onPress: () => void;
}

/** A button in the head of the pane. */
export function Action({ label, icon, letter, primary = false, busy = false, focus, expanded, onPress }: ActionProps) {
  const { writable } = useWrites();
  return (
    <Button
      size="sm"
      variant={primary ? 'primary' : 'secondary'}
      disabled={!writable}
      aria-busy={busy || undefined}
      aria-expanded={expanded}
      data-focus={focus}
      data-pane-key={letter}
      aria-keyshortcuts={letter}
      onClick={onPress}
    >
      <Icon name={icon} size={14} />
      {label}
      {letter !== undefined && writable && (
        <kbd className="kbd" aria-hidden="true">
          {letter}
        </kbd>
      )}
    </Button>
  );
}
