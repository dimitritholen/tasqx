/** How a person names a node (D329): the one place that reads what was typed. */

/** A short id, a `type:id` or a uuid; anything else is words to search for. */
export function isReference(text: string): boolean {
  return /^(#?\d+|(task|memory|annotation|project):.+|[0-9a-f]{8}-[0-9a-f-]{27})$/i.test(text);
}

/** `#12` or `12` is a short id; anything else goes to the daemon as written. */
export function taskRef(text: string): number | string {
  const bare = text.trim().replace(/^#/, '');
  return /^\d+$/.test(bare) ? Number(bare) : bare;
}
