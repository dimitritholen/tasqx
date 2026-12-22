import { EmptyState } from '../ui/primitives';

/** The pane of an item that was opened while the daemon is away and is not held (#299). It is read by itself on the way back. */
export function NotReadYet({ name }: { name: string }) {
  return <EmptyState title={`${name} is not loaded`} message="It was not read before tasqx went away. It loads once tasqx is back." />;
}
