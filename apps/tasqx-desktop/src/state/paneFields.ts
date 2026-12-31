import type { ApiClient } from '../api/client';
import { toApiError, type Capabilities } from '../api/envelope';
import type { ApiError } from '../api/envelope';
import { typedIn, typedSince, type FormDraft } from './forms';
import { dropElsewhere, keep as keepFor, keptFor, moveDrafts, NO_OWNER, ownerOf, type OwnerState, type Store, type Typed } from './draftOwner';
import { lostWrite } from './lostWrites';
import { nextEdit, sameText, withKey, type Match, type PaneText, type PaneWrite } from './paneText';
import type { DashboardState } from './store';

/** What was typed in each field of the task pane, and the write each has out (D329). */

export type { Match, PaneText, PaneWrite, TaskName } from './paneText';
export { movedOn, nextEdit, sameText, withKey } from './paneText';

/** What the store keeps for the fields of the task pane, beside the edit drafts. */
export interface FieldsState extends OwnerState {
  /** Unsent text, by `paneKey`. */
  paneText: Record<string, PaneText>;
  /** The writes to the store open now that are out or were refused, by `paneKey` (`Typed`). */
  paneWrites: Record<string, PaneWrite>;
  /** The writes to the store open now that got no answer (`Typed`). */
  unanswered: Record<string, true | string>;
  /** Per task, how many of its writes that are out were acknowledged: only the read after them is. */
  acknowledged: Record<string, number>;
  /** The forms outside the pane with something in them, by `paneKey`. */
  forms: Record<string, FormDraft>;
  /** The tasks a write of which waits on the read that compares first: nothing of it has left yet. */
  comparing: Record<string, number>;
}

export const NO_FIELDS: FieldsState = { paneText: {}, paneWrites: {}, unanswered: {}, acknowledged: {}, forms: {}, comparing: {}, ...NO_OWNER };

/** The field the one write of a form is known under. */
export const FORM = 'form';

export const paneKey = (task: string, kind: string): string => `${task}:${kind}`;

/** What the parts of the store that belong to the pane read and change of it. */
export interface PaneHost {
  read: () => DashboardState;
  set: (patch: Partial<DashboardState>) => void;
  /** Another store is open: let go of all that was read from the one before (D336). */
  forget: () => void;
}

/** What is in the field or the form under `key` now, by the name of each field. */
function valuesAt({ paneText, forms, drafts }: DashboardState, key: string): Record<string, string> {
  const typed = paneText[key];
  if (typed !== undefined) return { text: typed.text };
  const [task, kind] = key.split(':') as [string, string];
  return { ...(forms[key] ?? (kind === FORM ? drafts[task] : undefined))?.values };
}

/** Which edit each of those values is. */
function editsAt({ paneText, forms }: DashboardState, key: string): Record<string, number> {
  const typed = paneText[key];
  return typed !== undefined ? { text: typed.edit } : { ...forms[key]?.edits };
}

/** Taken back before it was sent: there is nothing to say of it, and what was typed stays. */
export class NotSent extends Error {}

export class PaneFields {
  /** The errors the client told of, the key each was kept under (null where one was kept already), and the store it went to. */
  private readonly heard = new WeakMap<ApiError, { key: string | null; to: Store }>();
  /** Which store each connection was on: a write that gets no answer is of the store it went to, whichever is open when that is known. */
  private readonly stores = new Map<string, Store>();
  private unwatch: () => void = () => {};

  constructor(private readonly host: PaneHost) {}

  /** Know every write of `client` that gets no answer, also one that no field or form here made. */
  watch(client: ApiClient | null): void {
    this.unwatch();
    this.unwatch =
      client?.onLost((error, method, params, connection) => {
        const { key, what } = lostWrite(this.host.read(), method, params);
        const to = this.stores.get(connection) ?? this.live();
        const known = keptFor(this.host.read(), to).unanswered[key] !== undefined;
        this.heard.set(error, { key: known ? null : key, to });
        if (!known) this.setUnanswered(to, key, what);
      }) ?? (() => {});
  }

  /** `client` is on the store `capabilities` names: only what was typed for that one is on screen (D336). */
  onStore(client: ApiClient, capabilities: Capabilities): void {
    const { owner, label } = ownerOf(client, capabilities);
    this.stores.set(client.connection, { owner, label });
    moveDrafts(this.host, owner, label);
  }

  /** The store open now. */
  live(): Store {
    const { owner, ownerLabel } = this.host.read();
    return { owner, label: ownerLabel };
  }

  /** Let go of something typed for another store. */
  dropElsewhere(owner: string, from: keyof Typed, key: string): void {
    dropElsewhere(this.host, owner, from, key);
  }

  /** `read` is the comparison a write of `task` waits on: until it is in, nothing of that write has left. */
  async comparing<T>(task: string, read: () => Promise<T>): Promise<T> {
    const count = (by: number) => withKey(this.host.read().comparing, task, (this.host.read().comparing[task] ?? 0) + by || null);
    this.host.set({ comparing: count(1) });
    try {
      return await read();
    } finally {
      this.host.set({ comparing: count(-1) });
    }
  }

  /** Keep, or with null drop, one pane field's text. */
  setText(task: string, kind: string, value: Omit<PaneText, 'edit'> | null): void {
    const [edit, { paneText }] = [nextEdit(), this.host.read()];
    this.keep(paneKey(task, kind), value === null ? null : { ...value, edit, begun: paneText[paneKey(task, kind)]?.begun ?? edit });
  }

  /** The reader lets an edit go. A write it has out stays known: there is one at a time. */
  discard(task: string, kind: string): void {
    const key = paneKey(task, kind);
    const write = this.host.read().paneWrites[key];
    this.keep(key, null);
    this.setForm(key, null);
    if (write !== undefined) this.setWrite(key, { ...write, error: null, dropped: write.busy });
  }

  has(task: string, kind: string): boolean {
    return this.host.read().paneText[paneKey(task, kind)] !== undefined;
  }

  /** Something chosen beside the text changed what it means: that is an edit of it too. */
  touch(task: string, kind: string): void {
    const typed = this.host.read().paneText[paneKey(task, kind)];
    const edit = nextEdit();
    if (typed !== undefined) this.keep(paneKey(task, kind), { ...typed, edit, begun: edit });
  }

  /** Remember what the reference in a field named, unless it was typed over since. */
  setTarget(task: string, kind: string, text: string, target: Match): void {
    const key = paneKey(task, kind);
    const typed = this.host.read().paneText[key];
    if (typed !== undefined && typed.text.trim() === text) this.keep(key, { ...typed, target });
  }

  /**
   * Run `send` unless the last one for this task and field is still out, also
   * when the pane was closed and opened in between: the same intent is not
   * sent twice. The text it sent goes once it has landed. Its refusal waits
   * under the same key until it has been read. For an edit `send` answers
   * what the newest read of the thing says.
   */
  async submitOnce(task: string, field: string, send: () => Promise<string | void>): Promise<boolean> {
    const [key, state, to] = [paneKey(task, field), this.host.read(), this.live()];
    if (state.paneWrites[key]?.busy === true) return false;
    const [text, form] = [state.paneText[key], state.forms[key]];
    this.setWrite(key, { busy: true, error: null, sent: valuesAt(state, key), at: editsAt(state, key) });
    // It settles under the store it was sent for, whichever is open by then (D336).
    try {
      const read = await send();
      this.landed(to, key, text, read);
      // One that was let go took its form along: the form there now was begun after it.
      if (keptFor(this.host.read(), to).paneWrites[key]?.dropped !== true) this.formLanded(to, key, form);
      this.setWrite(key, null, to);
      return true;
    } catch (err) {
      if (err instanceof NotSent) {
        this.setWrite(key, null, to);
        return false;
      }
      const error = toApiError(err);
      // Only the client knows whether a write left and got no answer; a read that failed did not write.
      const lost = this.heard.has(error);
      if (lost) this.lost(task, form?.name ?? true, error);
      const { dropped = false, sent = {} } = keptFor(this.host.read(), to).paneWrites[key] ?? {};
      this.setWrite(key, { busy: false, error: dropped || lost ? null : error, sent }, to);
      return false;
    } finally {
      this.settled(task);
    }
  }

  /** A write of this task was acknowledged. Whatever is read after it, it is saved. */
  acknowledge(task: string): void {
    const { acknowledged } = this.host.read();
    if (this.isOut(task)) this.host.set({ acknowledged: withKey(acknowledged, task, (acknowledged[task] ?? 0) + 1) });
  }

  /** One of the task's writes is over, and with it one acknowledgement; with none out there is none left to keep. */
  private settled(task: string): void {
    const { acknowledged } = this.host.read();
    const left = (acknowledged[task] ?? 0) - 1;
    if (left >= 0) this.host.set({ acknowledged: withKey(acknowledged, task, this.isOut(task) && left > 0 ? left : null) });
  }

  private isOut(task: string): boolean {
    return Object.entries(this.host.read().paneWrites).some(([key, { busy }]) => busy && key.startsWith(`${task}:`));
  }

  /** Type in one field of a form outside the pane; `blank` is what it began with. */
  typeForm(owner: string, start: Pick<FormDraft, 'name' | 'blank' | 'verbatim' | 'rev'>, field: string, value: string): void {
    const key = paneKey(owner, FORM);
    this.setForm(key, typedIn(this.host.read().forms[key] ?? { ...start, values: start.blank, edits: {} }, field, value));
  }

  /**
   * What a form changes was read again, or stored: what is still typed in it
   * is held to that from here on, and a field nobody typed in holds what it
   * says now. An old value left there would be taken for what was sent.
   */
  rebaseForm(owner: string, onto: Pick<FormDraft, 'blank' | 'rev'>): void {
    const form = this.host.read().forms[paneKey(owner, FORM)];
    if (form === undefined) return;
    const typed = Object.keys(form.edits).map((field) => [field, form.values[field]!]);
    this.setForm(paneKey(owner, FORM), { ...form, ...onto, values: { ...onto.blank, ...Object.fromEntries(typed) } });
  }

  hasForm(owner: string): boolean {
    return this.host.read().forms[paneKey(owner, FORM)] !== undefined;
  }

  private setForm(key: string, form: FormDraft | null, to = this.live()): void {
    keepFor(this.host, to, { from: 'forms', key, value: form });
  }

  private formLanded(to: Store, key: string, sent: FormDraft | undefined): void {
    const now = keptFor(this.host.read(), to).forms[key];
    if (now !== undefined && sent !== undefined) this.setForm(key, typedSince(now, sent), to);
  }

  /** The reader has looked what became of the unanswered writes under this key, on the store open now. Nothing else ends that. */
  checked(key: string): void {
    this.setUnanswered(this.live(), key, null);
  }

  /** Whoever sent the write knows best what it was of: it is one fact, not a second beside what the client told. */
  private lost(key: string, what: true | string, error: ApiError): void {
    const heard = this.heard.get(error);
    const to = heard?.to ?? this.live();
    if (typeof heard?.key === 'string' && heard.key !== key) this.setUnanswered(to, heard.key, null);
    // What is known already has the words for it, as with a project.
    this.setUnanswered(to, key, keptFor(this.host.read(), to).unanswered[key] ?? what);
  }

  private setUnanswered(to: Store, key: string, value: true | string | null): void {
    keepFor(this.host, to, { from: 'unanswered', key, value });
  }

  /** The edit that was sent is done. One made since stays, on what was read and never on what was only sent. */
  private landed(to: Store, key: string, sent: PaneText | undefined, read: string | void): void {
    const now = keptFor(this.host.read(), to).paneText[key];
    if (now === undefined || sent === undefined) return;
    // Something added, only typed away from what was sent and back, is what landed: it is not sent twice.
    const back = now.base === undefined && now.begun === sent.begun && sameText(false, now.text, sent.text);
    if (now.edit === sent.edit || back) this.keep(key, null, to);
    else if (read === sent.text) this.keep(key, { ...now, base: read, saved: undefined }, to);
    else this.keep(key, { ...now, saved: sent.text }, to);
  }

  private keep(key: string, value: PaneText | null, to = this.live()): void {
    keepFor(this.host, to, { from: 'paneText', key, value });
  }

  /** Let a refusal go; a write that is out stays known. */
  settle(task: string, field: string): void {
    const key = paneKey(task, field);
    const write = this.host.read().paneWrites[key];
    if (write?.busy === false) this.setWrite(key, { ...write, error: null });
  }

  /** With nothing out or refused there is nothing to keep. */
  private setWrite(key: string, value: PaneWrite | null, to = this.live()): void {
    const kept = value !== null && (value.busy || value.error !== null);
    keepFor(this.host, to, { from: 'paneWrites', key, value: kept ? value : null });
  }
}
