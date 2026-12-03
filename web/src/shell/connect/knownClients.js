// The AI tools Windmill knows by name, in Connect's order: each one's id, its name, the type glyph that marks it on Connect
// and in Settings (never its vendor's logo), and the whole names it registers with when it signs in, matched without
// regard to case. A tool registered under any other name, "Evil Claude Exfil" or "Precursor" among them, is none of
// them: it is listed by its own name in Settings and lights no row on Connect. Plain data, read by both pages, so it
// holds no copy.

import { Code, MessageCircle, Terminal } from 'lucide-react';

export const KNOWN_CLIENTS = [
  { id: 'claude', name: 'Claude', mark: MessageCircle, registers: /^(claude|claude desktop|claude\.ai)$/i },
  { id: 'chatgpt', name: 'ChatGPT', mark: MessageCircle, registers: /^chatgpt$/i },
  { id: 'cursor', name: 'Cursor', mark: Code, registers: /^cursor$/i },
  { id: 'vscode', name: 'VS Code', mark: Code, registers: /^(visual studio code|visual studio code - insiders|vs ?code)$/i },
  // Claude Code registers under the name the person gave the server, in brackets: "Claude Code (windmill)".
  { id: 'claude-code', name: 'Claude Code', mark: Terminal, registers: /^claude[ -]code( \([^()]+\))?$/i },
  { id: 'codex', name: 'Codex', mark: Terminal, registers: /^(codex|codex cli|openai codex|codex-mcp-client)$/i },
];

// The known client a grant was made to, by the name it registered with; null for any other.
export function knownClientOf(grant) {
  const name = String(grant?.name ?? '').trim();
  return KNOWN_CLIENTS.find((client) => client.registers.test(name)) ?? null;
}
