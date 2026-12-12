/** A node a log is read from, as the page's `node` parameter names it:
 * `server:<id>` or `worker:<id>`. */
export interface LogNode {
  role: 'server' | 'worker';
  id: string;
}

export function logNodeParam(node: LogNode): string {
  return `${node.role}:${node.id}`;
}

export function parseLogNode(param: string | null): LogNode | null {
  if (!param) return null;
  const at = param.indexOf(':');
  const role = param.slice(0, at);
  const id = param.slice(at + 1);
  if ((role !== 'server' && role !== 'worker') || !id) return null;
  return { role, id };
}
