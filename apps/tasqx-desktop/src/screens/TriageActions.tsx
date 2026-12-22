import { Action } from './PaneAction';
import type { TriageDesk } from './triageDesk';

/** What can be decided of a proposal, in the head of its pane where another task has its timer (#110). */
export function TriageActions({ desk }: { desk: TriageDesk }) {
  const { busy, form } = desk;
  return (
    <>
      <Action label="Accept" icon="check" letter="y" primary busy={busy} onPress={desk.accept} />
      <Action label="Decline" icon="close" letter="x" expanded={form === 'decline'} onPress={() => desk.toggle('decline')} />
      <Action label="Duplicate" icon="copy" letter="u" expanded={form === 'duplicate'} onPress={() => desk.toggle('duplicate')} />
    </>
  );
}
