import type { ApiError } from '../api/envelope';
import type { EditField, TaskDraft } from '../state/edit';
import { EDIT_LABELS } from '../state/edit';
import type { FormDraft } from '../state/forms';
import { FORM, paneKey, sameText } from '../state/paneFields';
import { ACTIONS } from '../state/openTask';
import { projectChange } from '../state/lostWrites';
import type { PaneText, PaneWrite } from '../state/paneFields';
import { selectRowById } from '../state/store';
import type { DashboardState, DashboardStore } from '../state/store';
import type { Typed as Drafts, Went } from '../state/draftOwner';
import { leftName } from './LeftText';
import { excerpt } from './paneNames';

/** A thing in words and, where it is of a store that is not open now, what it has to do with which. */
export interface Named {
  what: string;
  store?: { went: Went; label: string };
}

/** What would go, or may go, if the window closed now (D336), in words. */
export interface Lost {
  /** Typed, and neither stored nor in a write: gone for certain. */
  unsaved: (Named & { text: string })[];
  /** Sent and not acknowledged yet: saved or not. */
  sending: Named[];
  /** Never answered, and not checked since (D329). */
  unanswered: Named[];
}

export const isNothing = ({ unsaved, sending, unanswered }: Lost): boolean => unsaved.length + sending.length + unanswered.length === 0;

const named = (shortId: number, title: string) => `#${shortId} “${excerpt(title)}”`;

/** `#3 “Its title”`, of a task this window has read. */
function taskName(store: DashboardStore, id: string): string {
  const { selected, memoryDetail } = store.getState();
  const open = [selected.data, memoryDetail.data.task].find((each) => each?.id === id);
  const task = store.task.newest(id) ?? open ?? selectRowById(store.getState(), id);
  return task === undefined ? 'a task' : named(task.short_id, task.title);
}

function changeTo(store: DashboardStore, id: string): string {
  const project = store.getState().projects.data.find((each) => each.id === id);
  if (project !== undefined) return projectChange(project);
  if (id === 'task.bulk') return 'a change to several tasks';
  return `a change to ${taskName(store, id)}`;
}

/** The writes to the store open now that got no answer, in words, by the key that ends each. */
export const unansweredNames = (store: DashboardStore): [key: string, name: string][] =>
  Object.entries(store.getState().unanswered).map(([key, what]) => [key, what === true ? changeTo(store, key) : what]);

/** The refusals of a press on a task (D368), in words, by its uuid: the pane shows that of its own task. */
export const refusedPresses = (store: DashboardStore): { id: string; name: string; task: string; error: ApiError }[] =>
  Object.entries(store.getState().paneWrites).flatMap(([key, { error }]) => {
    const id = key.split(':', 1)[0]!;
    return error === null || key !== paneKey(id, ACTIONS) ? [] : [{ id, name: changeTo(store, id), task: taskName(store, id), error }];
  });

/** The writes to other stores that got no answer, in words, and the label of the store each went to: only there can it be checked (D336). */
export const unansweredElsewhere = ({ elsewhere }: DashboardState): { key: string; name: string; label: string }[] =>
  Object.entries(elsewhere).flatMap(([owner, { unanswered, label }]) =>
    Object.entries(unanswered).map(([key, what]) => ({ key: `${owner}/${key}`, name: what === true ? 'a change to a task' : what, label })),
  );

/** One field that someone typed in. */
interface Typed {
  /** Its name in the write that sends it. */
  field: string;
  /** Said before its value; none where it is all there is. */
  label?: string;
  value: string;
  /** What is known to be stored already. */
  stored: (string | undefined)[];
  /** Whether it is stored with its whitespace. */
  verbatim: boolean;
  /** The edit it was begun anew with, emptied first: a write sent before that is not of it. */
  begun?: number;
}

/** Everything typed under one key: what it is, and its fields. */
interface Edit {
  /** The key of its write. */
  key: string;
  what: string;
  fields: Typed[];
  /** Where it is kept, and under which key. */
  from: keyof Drafts;
  at: string;
}

const ofDraft = (draft: TaskDraft): Edit => ({
  key: paneKey(draft.id, FORM),
  what: `changes to ${named(draft.shortId, draft.base.title)}`,
  from: 'drafts',
  at: draft.id,
  fields: (Object.keys(draft.edits) as EditField[]).map((field) => ({
    field,
    label: EDIT_LABELS[field],
    value: draft.values[field],
    stored: [draft.base[field]],
    verbatim: false,
  })),
});

/** A choice beside a text is no text of its own. */
const ofText = ([key, typed]: [string, PaneText]): Edit[] =>
  typed.kind === 'link-kind'
    ? []
    : [
        {
          key,
          what: `${leftName(typed)} for ${named(typed.task.shortId, typed.task.title)}`,
          from: 'paneText',
          at: key,
          // An edit of a stored body sends it as typed; everything else is trimmed. Something
          // added is stored nowhere yet, also when one like it was (D329).
          fields: [
            { field: 'text', value: typed.text, stored: typed.base === undefined ? [''] : [typed.base, typed.saved], verbatim: typed.base !== undefined, begun: typed.begun },
          ],
        },
      ];

/** Nothing is lost with a field that was emptied: there is nothing in it. A form makes something new: none of it is stored. */
function ofForm([key, form]: [string, FormDraft]): Edit {
  const { name, blank, values, edits } = form;
  const alone = Object.keys(blank).length === 1;
  const typed = Object.keys(blank).filter((field) => edits[field] !== undefined && values[field]!.trim() !== '');
  const label = (field: string) => (alone ? undefined : `${field[0]!.toUpperCase()}${field.slice(1)}`);
  const verbatim = (field: string) => form.verbatim?.includes(field) === true;
  return {
    key,
    what: name,
    from: 'forms',
    at: key,
    fields: typed.map((field) => ({ field, label: label(field), value: values[field]!, stored: [blank[field]], verbatim: verbatim(field), begun: form.emptied?.[field] })),
  };
}

/** What a write that has left has with it, and which edit each of that was. */
type Sent = Pick<PaneWrite, 'sent' | 'at'>;

/** What of `sent` this field is on its way as: nothing when it was begun anew after it went (D329). */
const sentAs = ({ field, begun }: Typed, sent: Sent | undefined): string | undefined => {
  const at = sent?.at?.[field];
  return begun !== undefined && at !== undefined && begun > at ? undefined : sent?.sent[field];
};

/** Whether a value is neither what is stored nor what is on its way, compared as the field stores it. */
const isUnsaved = (typed: Typed, sent: Sent | undefined) =>
  ![...typed.stored, sentAs(typed, sent)].some((known) => known !== undefined && sameText(typed.verbatim, known, typed.value));

const spelled = ({ label, value }: Typed) => (label === undefined ? value : `${label}: ${value.trim() || '(none)'}`);

/**
 * The writes that are out and not acknowledged, by key. An acknowledgement
 * names only its task, so with two of its writes out both still count.
 */
function outKeys(store: DashboardStore): string[] {
  const { paneWrites, acknowledged, comparing } = store.getState();
  const taskOf = (key: string) => key.split(':', 1)[0]!;
  // One that waits on the read that compares first has not left.
  const out = Object.keys(paneWrites).filter((key) => paneWrites[key]!.busy && comparing[taskOf(key)] === undefined);
  return out.filter((key) => out.filter((other) => taskOf(other) === taskOf(key)).length > (acknowledged[taskOf(key)] ?? 0));
}

const editsOf = ({ drafts, paneText, forms }: Drafts): Edit[] => [
  ...Object.values(drafts).map(ofDraft),
  ...Object.entries(paneText).flatMap(ofText),
  ...Object.entries(forms).map(ofForm),
];

/** What of `edit` is not saved, in words; null with nothing. `sent` is its write that has left. */
function unsavedOf(edit: Edit, sent?: Sent): string | null {
  const left = edit.fields.filter((field) => isUnsaved(field, sent));
  return left.length === 0 ? null : left.map(spelled).join('\n');
}

/** Something typed for another store than the one open now (D336), and how to let go of it. */
export interface Aside {
  owner: string;
  from: keyof Drafts;
  at: string;
  what: string;
  /** The store it was typed for, as its owner's `label`. */
  label: string;
  text: string;
}

const busy = (write: PaneWrite | undefined) => (write?.busy === true ? write : undefined);

/** Everything typed for other stores, or before any store answered, that is not saved nor on its way. */
export const typedElsewhere = ({ elsewhere }: DashboardState): Aside[] =>
  Object.entries(elsewhere).flatMap(([owner, typed]) =>
    editsOf(typed).flatMap((edit) => {
      const text = unsavedOf(edit, busy(typed.paneWrites[edit.key]));
      return text === null ? [] : [{ owner, from: edit.from, at: edit.at, what: edit.what, label: typed.label, text }];
    }),
  );

/** The writes for other stores that are still out, in words: one that does not wait on a connection lands where it was sent from (D336). */
const sentElsewhere = ({ elsewhere }: DashboardState): Named[] =>
  Object.values(elsewhere).flatMap((typed) => {
    const names = new Map(editsOf(typed).map(({ key, what }) => [key, what]));
    return Object.keys(typed.paneWrites)
      .filter((key) => busy(typed.paneWrites[key]) !== undefined)
      .map((key) => ({ what: names.get(key) ?? 'a change', store: { went: 'typed for', label: typed.label } }));
  });

/** `writesOut` is what the connection has out, which also has the writes that no form or button keeps. */
export function whatIsLost(store: DashboardStore, writesOut: number): Lost {
  const state = store.getState();
  const edits = editsOf(state);
  const out = new Set(outKeys(store));
  // What a write has with it is on its way once it left, and saved once acknowledged; not before it left.
  const sentWith = (key: string) => (state.paneWrites[key]?.busy === true && state.comparing[key.split(':', 1)[0]!] === undefined ? state.paneWrites[key] : undefined);
  const unsaved = [
    ...edits.flatMap((edit) => {
      const text = unsavedOf(edit, sentWith(edit.key));
      return text === null ? [] : [{ what: edit.what, text }];
    }),
    ...typedElsewhere(state).map(({ what, label, text }) => ({ what, store: { went: 'typed for' as const, label }, text })),
  ];
  const names = new Map(edits.map(({ key, what }) => [key, what]));
  const sending = new Set([...out].map((key) => names.get(key) ?? changeTo(store, key.split(':', 1)[0]!)));
  const others = writesOut - sending.size;
  if (others > 0) sending.add(sending.size === 0 ? 'a change' : 'another change');
  // An undo that waits for its turn is not among what is out yet.
  const waiting = store.task.steps.waiting();
  if (waiting > 0) sending.add(waiting === 1 ? 'an undo or redo' : `${waiting} undos or redos`);
  const elsewhere = unansweredElsewhere(state).map(({ name, label }): Named => ({ what: name, store: { went: 'sent to', label } }));
  const here = (what: string): Named => ({ what });
  return {
    unsaved,
    sending: [...[...sending].map(here), ...sentElsewhere(state)],
    unanswered: [...unansweredNames(store).map(([, name]) => here(name)), ...elsewhere],
  };
}
