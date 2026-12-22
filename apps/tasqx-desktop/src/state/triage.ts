import type { ApiClient } from '../api/client';
import type { EventListResult, EventRow, TaskDetail } from '../api/types';
import type { Proposal, TriageListResult } from '../api/triage';
import type { Match } from './paneFields';

/** The triage inbox (D238, #110): its read, what can be decided of a proposal, and which one comes next. */

/** The slot the inbox is held in. */
export const INBOX = 'triage';

/** How many proposals are shown at once: the list fills up again as they are decided. */
export const INBOX_PAGE = 100;

export interface Inbox extends TriageListResult {
  at: number;
}

export async function readInbox(client: ApiClient): Promise<Inbox> {
  const result = await client.request<TriageListResult>('task.triage_list', { limit: INBOX_PAGE });
  return { ...result, at: Date.now() };
}

export type Decision = { action: 'accept' } | { action: 'decline'; reason: string } | { action: 'duplicate'; of: Match };

/** The fields of the pane a decision is written under: one of them is out at a time. */
export const DECISIONS = ['accept', 'decline', 'duplicate'] as const;

/** What a decision sends beside the proposal it is about. A blank reason is none. */
export function decisionParams(decision: Decision): Record<string, string> {
  if (decision.action === 'duplicate') return { action: 'duplicate', of: decision.of.node.replace(/^task:/, '') };
  const reason = decision.action === 'decline' ? decision.reason.trim() : '';
  return { action: decision.action, ...(reason === '' ? {} : { reason }) };
}

/** What was done to `#12`, in words. */
export function decided(shortId: number, decision: Decision): string {
  if (decision.action === 'accept') return `Accepted #${shortId}.`;
  if (decision.action === 'decline') return `Declined #${shortId}.`;
  return `Marked #${shortId} a duplicate of #${decision.of.shortId}.`;
}

/** What the reader saw of a proposal: if any of it changes, what they decided is not sent. */
export const proposalSeen = (task: TaskDetail): string =>
  JSON.stringify([task.title, task.status, task.project, task.annotations_total, task.checks.map(({ body }) => body), task.claimed_by ?? null]);

/** The proposal after `shortId`, or with none after it the last one before it. The list goes by number. */
export function nextAfter(proposals: Proposal[], shortId: number): number | null {
  const others = proposals.map(({ short_id }) => short_id).filter((id) => id !== shortId);
  return others.find((id) => id > shortId) ?? others.at(-1) ?? null;
}

/** What is said of the last decision. */
export interface TriageSaid {
  /** The uuid of the proposal it was about. */
  task: string;
  text: string;
  /** Which proposal took its place on the screen, null for none; absent when the reader had gone elsewhere. */
  next?: number | null;
}

/** How a task left triage, or null when it never was in it. */
export interface Outcome {
  task: string;
  how: string | null;
}

function howOf({ op, payload }: EventRow): string | null {
  if (op === 'accept') return 'was accepted';
  if (op === 'duplicate' || payload?.['duplicate_of'] !== undefined) return 'was marked a duplicate';
  return op === 'cancel' && payload?.['from'] === 'triage' ? 'was declined' : null;
}

export async function readOutcome(client: ApiClient, task: string): Promise<Outcome> {
  const ops = client.supportsParam('event.list', 'ops') ? { ops: ['accept', 'cancel', 'duplicate'] } : {};
  const { events } = await client.request<EventListResult>('event.list', { ref: task, limit: 50, ...ops });
  return { task, how: events.map(howOf).find((how) => how !== null) ?? null };
}
