/** A filter value as the grammar takes it (`GRAMMAR` in core's filter/grammar.rs): quoted unless it is a plain word, with a backslash before a quote or a backslash. */
const quoted = (value: string): string => (/^[\w./-]+$/.test(value) ? value : `"${value.replace(/["\\]/g, '\\$&')}"`);

/** The one way a screen asks for a project's tasks, whatever it is called (D328). */
export const projectFilter = (name: string): string => `project:${quoted(name)}`;
