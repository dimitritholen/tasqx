/** `task:<uuid>` → `['task', '<uuid>']`. */
export function splitNodeId(nodeId: string): [string, string] {
  const at = nodeId.indexOf(':');
  return at < 0 ? ['', nodeId] : [nodeId.slice(0, at), nodeId.slice(at + 1)];
}
