// A step's workspace as the room reads it: { subtasks: [{ id, label, done }], note: '', links: [{ id, url, title, domain }] }.

export function emptyWorkspace() {
  return { subtasks: [], note: '', links: [] };
}

// An address as a person typed it, read as a link: a scheme where none was given, the domain it names, and the title the
// person gave it, empty where they gave none. Null for text that names no address.
export function workspaceLink(value) {
  const input = typeof value === 'string' ? { url: value } : value;
  const trimmed = input.url.trim();
  if (!trimmed) return null;
  const hasScheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(trimmed);
  let url;
  try {
    url = new URL(hasScheme ? trimmed : `https://${trimmed}`);
  } catch {
    return null;
  }
  return { url: url.href, title: input.title?.trim() ?? '', domain: url.hostname.replace(/^www\./, '') };
}

// null when there are no sub-tasks.
export function arcFraction(ws) {
  const total = ws.subtasks.length;
  if (total === 0) return null;
  const done = ws.subtasks.filter((subtask) => subtask.done).length;
  return done / total;
}
