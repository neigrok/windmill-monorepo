// workspace: { subtasks: [{ id, label, done }], note: '', links: [{ id, url, title, domain }] }
// Every op returns a new workspace.

export function emptyWorkspace() {
  return { subtasks: [], note: '', links: [] };
}

export function addSubtask(ws, label) {
  const text = label.trim();
  if (!text) return ws;
  return { ...ws, subtasks: [...ws.subtasks, { id: newId(), label: text, done: false }] };
}

export function toggleSubtask(ws, subtaskId) {
  return {
    ...ws,
    subtasks: ws.subtasks.map((subtask) =>
      subtask.id === subtaskId ? { ...subtask, done: !subtask.done } : subtask),
  };
}

export function editSubtask(ws, subtaskId, label) {
  const text = label.trim();
  if (!text) return ws;
  return {
    ...ws,
    subtasks: ws.subtasks.map((subtask) =>
      subtask.id === subtaskId ? { ...subtask, label: text } : subtask),
  };
}

export function deleteSubtask(ws, subtaskId) {
  return { ...ws, subtasks: ws.subtasks.filter((subtask) => subtask.id !== subtaskId) };
}

export function setNote(ws, markdown) {
  return { ...ws, note: markdown };
}

export function addLink(ws, value) {
  const link = workspaceLink(value);
  if (!link) return ws;
  return { ...ws, links: [...ws.links, { id: newId(), url: link.url, title: link.title || link.domain, domain: link.domain }] };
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

export function deleteLink(ws, linkId) {
  return { ...ws, links: ws.links.filter((link) => link.id !== linkId) };
}

// null when there are no sub-tasks.
export function arcFraction(ws) {
  const total = ws.subtasks.length;
  if (total === 0) return null;
  const done = ws.subtasks.filter((subtask) => subtask.done).length;
  return done / total;
}

function newId() {
  return crypto.randomUUID?.() ?? `ws-${Date.now()}-${Math.round(Math.random() * 1e6)}`;
}
