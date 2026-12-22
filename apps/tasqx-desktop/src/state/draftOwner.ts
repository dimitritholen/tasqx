import type { ApiClient } from '../api/client';
import type { Capabilities } from '../api/envelope';
import type { TaskDraft } from './edit';
import type { FormDraft } from './forms';
import type { PaneHost, PaneText, PaneWrite } from './paneFields';
import { withKey } from './paneText';
import type { DashboardState } from './store';

/**
 * Whose drafts are on screen (D336). Everything typed for a store, and every
 * write to it, belongs to that store, under one owner key; only a store that
 * says which it is, by its `store_id` and its file, can have them back. The
 * screens see what is kept for the store open now and nothing else: this is
 * the one place it changes hands, and a write settles under the owner it was
 * sent for, whichever store is open by then.
 */

/** Everything kept for one store, under the keys the screens keep it by: what was typed, and the writes of it. */
export interface Typed {
  paneText: Record<string, PaneText>;
  forms: Record<string, FormDraft>;
  drafts: Record<string, TaskDraft>;
  /** The writes that are out or were refused, by `paneKey`. */
  paneWrites: Record<string, PaneWrite>;
  /**
   * The writes that got no answer: saved or not, until the reader has checked,
   * which they can only on the store they went to. By the uuid of their task,
   * or, for one of no task, in words (`lostWrite`).
   */
  unanswered: Record<string, true | string>;
}

/** What was typed for a store that is not open now, and when, in words: `for <its file>`, or `before any store answered`. */
export interface Elsewhere extends Typed {
  label: string;
}

export interface OwnerState {
  /** The store open now: `id:` its `store_id` and file, or a name for this connection alone when it gives none. */
  owner: string;
  ownerLabel: string;
  /** What was typed for every other store, by its owner. */
  elsewhere: Record<string, Elsewhere>;
  /** How many times another store was opened than the one before: what is built of a store's data is keyed on it. */
  switches: number;
}

/** Before any store answered nobody owns what is typed, and no store that answers later does either. */
export const NO_OWNER: OwnerState = { owner: 'none', ownerLabel: 'before any store answered', elsewhere: {}, switches: 0 };

/**
 * Who the store behind `client` is, and what to call it: its `store_id` and
 * its file together, as a copy of the file has the same id. One that gives
 * either not is that store for this connection only: no later one is the same.
 */
export function ownerOf(client: ApiClient, { store, store_id }: Capabilities): { owner: string; label: string } {
  const label = `for ${store ?? 'a store with no file'}`;
  const known = store_id !== null && store !== null;
  return { owner: known ? `id:${store_id} at ${store}` : `nameless:${client.connection}`, label };
}

const EMPTY: Typed = { paneText: {}, forms: {}, drafts: {}, paneWrites: {}, unanswered: {} };

const isEmpty = (typed: Typed) => Object.values(typedOf(typed)).every((kept) => Object.keys(kept).length === 0);

/** What a write to the store a label names is said to have been sent to: `sent to <its file>`. */
export function sentTo(label: string): string {
  const store = storeOf(label);
  return store === null ? `sent ${label}` : `sent to ${store}`;
}

/** The store a label names, in full; null for what was kept before any store answered. */
export const storeOf = (label: string): string | null => (label.startsWith('for ') ? label.slice(4) : null);

/** A store's file by its folder and name, as most are called `tasks.db`; anything that is no longer path as it is. */
export const shortStore = (store: string): string => /[^\\/]+[\\/][^\\/]+$/.exec(store)?.[0] ?? store;

/** All that is kept for a store, by the names in `Typed`. */
const typedOf = ({ paneText, forms, drafts, paneWrites, unanswered }: Typed): Typed => ({ paneText, forms, drafts, paneWrites, unanswered });

/** The store open now is `owner`: what was kept for the one before is put aside, and what was put aside for this one is back. */
export function moveDrafts(host: PaneHost, owner: string, label: string): void {
  const state = host.read();
  if (state.owner === owner) return void (state.ownerLabel !== label && host.set({ ownerLabel: label }));
  const { [owner]: back, ...others } = state.elsewhere;
  const mine = typedOf(state);
  const elsewhere = isEmpty(mine) ? others : { ...others, [state.owner]: { ...mine, label: state.ownerLabel } };
  // Everything read from the store before is that store's, its inspectors' too: it goes. Before the first, none was read.
  const switched = state.owner !== 'none';
  host.set({ owner, ownerLabel: label, elsewhere, ...typedOf({ ...EMPTY, ...back }), switches: state.switches + (switched ? 1 : 0) });
  if (switched) host.forget();
}

/** A store, as `ownerOf` names it. */
export interface Store {
  owner: string;
  label: string;
}

/** What is kept for `to`, open now or not. */
export function keptFor(state: DashboardState, to: Store): Typed {
  return to.owner === state.owner ? state : (state.elsewhere[to.owner] ?? EMPTY);
}

/** One thing kept under `from` by `key`, or with null let go of. */
export interface Entry<K extends keyof Typed> {
  from: K;
  key: string;
  value: Typed[K][string] | null;
}

/** Keep `entry` for `to`, which is the store open now or another. */
export function keep<K extends keyof Typed>(host: PaneHost, to: Store, { from, key, value }: Entry<K>): void {
  const state = host.read();
  const kept = keptFor(state, to);
  const now = { ...kept, [from]: withKey<Typed[K][string]>(kept[from] as Record<string, Typed[K][string]>, key, value) };
  if (to.owner === state.owner) return host.set({ [from]: now[from] });
  const others = { ...state.elsewhere };
  delete others[to.owner];
  host.set({ elsewhere: isEmpty(now) ? others : { ...others, [to.owner]: { ...now, label: state.elsewhere[to.owner]?.label ?? to.label } } });
}

/** Let go of one thing kept for another store. */
export function dropElsewhere(host: PaneHost, owner: string, from: keyof Typed, key: string): void {
  const was = host.read().elsewhere[owner];
  if (was !== undefined) keep(host, { owner, label: was.label }, { from, key, value: null });
}
