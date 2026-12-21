import type { TaskDetail } from '../api/types';
import { draftChanges, EDIT_LABELS } from '../state/edit';
import type { EditField } from '../state/edit';
import type { PaneText } from '../state/paneFields';
import { useStore } from '../state/store';
import { LeftText, typedFor } from './LeftText';
import { excerpt } from './paneNames';

/**
 * What was typed for a task that is gone, under the number it had (D329). The
 * number may be another task's by now: that text is neither lost nor its.
 */

const FIELDS: Record<string, string> = {
  tag: 'a tag',
  check: 'a check',
  note: 'an annotation',
  link: 'what to link it to',
  evidence: 'evidence for a check',
  'edit-note': 'an edit of an annotation',
  'move-note': 'where to move an annotation',
};

function saidOf({ task, kind, about }: PaneText): string {
  const field = FIELDS[kind.split(':', 1)[0]!] ?? 'text';
  const what = about === undefined ? field : `${field}, “${excerpt(about)}”`;
  return `This was ${what} for #${task.shortId} “${excerpt(task.title)}”, which is gone.`;
}

export function LeftForGoneTask({ sel, task }: { sel: number; task: TaskDetail | null }) {
  const { state, store } = useStore();
  const texts = typedFor(state.paneText, (text) => text.task.shortId === sel && text.task.id !== task?.id);
  // With no task in its place the editor itself still shows them.
  const drafts = task === null ? [] : Object.values(state.drafts).filter((draft) => draft.shortId === sel && draft.id !== task.id);
  if (texts.length === 0 && drafts.length === 0) return null;
  return (
    <div className="pane-s" data-focus-group="left">
      {drafts.map((draft) => (
        <LeftText
          key={draft.id}
          said={`These were changes to #${sel} “${excerpt(draft.base.title)}”, which is gone.`}
          text={Object.entries(draftChanges(draft))
            .map(([field, value]) => `${EDIT_LABELS[field as EditField]}: ${value ?? '(none)'}`)
            .join('\n')}
          onDiscard={() => store.edits.discardDraft(draft.id)}
        />
      ))}
      {texts.map((text) => (
        <LeftText
          key={`${text.task.id}:${text.kind}`}
          said={saidOf(text)}
          text={text.text}
          onDiscard={() => store.fields.setText(text.task.id, text.kind, null)}
        />
      ))}
    </div>
  );
}
