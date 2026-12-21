import { draftChanges, EDIT_LABELS } from '../state/edit';
import type { EditField } from '../state/edit';
import { useStore } from '../state/store';
import { leftName, LeftText, typedFor } from './LeftText';
import { apart, excerpt } from './paneNames';

/**
 * What was typed for a task that is gone, under the number it had (D329). The
 * number may be another task's by now: that text is neither lost nor its.
 */

/** Two tasks can have had the number, with the same title: a repeating one that was undone. */
const tail = (task: string, kind = '') => `${task.slice(-8)}${kind.slice(-8)}`;

/** `task` has the number now; `besides` is the one whose draft is on screen already. */
export function LeftForGoneTask({ sel, task, besides }: { sel: number; task?: string; besides?: string }) {
  const { state, store } = useStore();
  const texts = typedFor(state.paneText, (text) => text.task.shortId === sel && text.task.id !== task);
  const drafts = Object.values(state.drafts).filter((draft) => draft.shortId === sel && ![task, besides].includes(draft.id) && Object.keys(draft.edits).length > 0);
  if (texts.length === 0 && drafts.length === 0) return null;
  const left = [
    ...drafts.map((draft) => ({
      id: tail(draft.id),
      name: `changes to #${sel} “${excerpt(draft.base.title)}”`,
      were: 'These were',
      text: Object.entries(draftChanges(draft))
        .map(([field, value]) => `${EDIT_LABELS[field as EditField]}: ${value ?? '(none)'}`)
        .join('\n'),
      drop: () => store.edits.discard(draft.id),
    })),
    ...texts.map((typed) => ({
      id: tail(typed.task.id, typed.kind),
      name: `${leftName(typed)} for #${sel} “${excerpt(typed.task.title)}”`,
      were: 'This was',
      text: typed.text,
      drop: () => store.fields.setText(typed.task.id, typed.kind, null),
    })),
  ];
  const names = apart(left);
  return (
    <div className="pane-s" data-focus-group="left">
      {left.map(({ id, name, were, text, drop }, at) => (
        <LeftText key={id} name={names[at]!} said={`${were} ${name}, which is gone.`} text={text} onDiscard={drop} />
      ))}
    </div>
  );
}
