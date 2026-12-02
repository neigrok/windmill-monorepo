// The AI tools Connect sets up, in the page's order. Each client has its mark (a type glyph, never a vendor's logo), the
// kind of tool it is, the grant names that say it is connected, its one action and the blocks its steps open into:
//   steps    an ordered list, each step a phrase and an optional detail
//   install  the client's own install link as the step's button, with what happens next
//   heading  a heading inside the steps
//   code     a block to copy: its label, its text, what it is (url, command or config) and whether it is a command
//   line     a sentence under a block
// The steps say what each vendor's own guide says; menus drift, so each client names its guide, and the comment above it
// the day it was read (node connect-client-steps-drift): read again, and rewrite, before trusting them. No key ever rides in
// an action or a link: each carries the public server address alone.

import { Code, MessageCircle, Plug, Terminal } from 'lucide-react';
import { MCP_URL } from './mcpServer.js';
import { t } from '../i18n/index.js';

const SERVERS_JSON = `{ "mcpServers": { "windmill": { "url": "${MCP_URL}" } } }`;

export const CLIENTS = [
  // support.claude.com/en/articles/11175166, read 2026-12-03. Windmill registers clients on the fly and publishes no client
  // metadata document, so the OAuth client is Register automatically, not Claude's published identity.
  {
    id: 'claude', name: 'Claude', mark: MessageCircle, kind: t('shell.connect.kind.chat'),
    grant: /claude(?![\s-]*code)/i,
    action: { kind: 'copy', text: MCP_URL, what: 'url' },
    guide: 'https://support.claude.com/en/articles/11175166-getting-started-with-custom-connectors-using-remote-mcp',
    blocks: [
      { kind: 'steps', steps: [
        { phrase: t('shell.connect.claude.open'), detail: t('shell.connect.claude.openDetail') },
        { phrase: t('shell.connect.claude.add'), detail: t('shell.connect.claude.addDetail') },
        { phrase: t('shell.connect.claude.paste') },
        { phrase: t('shell.connect.claude.signIn'), detail: t('shell.connect.claude.signInDetail') },
      ] },
      { kind: 'code', label: t('shell.connect.serverUrl'), text: MCP_URL, what: 'url' },
    ],
  },
  // developers.openai.com/apps-sdk/deploy/connect-chatgpt (the same text at /plugins/deploy/connect-chatgpt), read
  // 2026-12-03: ChatGPT Plugins, Add custom MCP server, Create as a plugin, then @ in a new chat. Developer mode is gone.
  {
    id: 'chatgpt', name: 'ChatGPT', mark: MessageCircle, kind: t('shell.connect.kind.chat'),
    grant: /^(?!.*codex).*(chatgpt|openai)/i,
    action: { kind: 'copy', text: MCP_URL, what: 'url' },
    guide: 'https://developers.openai.com/apps-sdk/deploy/connect-chatgpt',
    blocks: [
      { kind: 'steps', steps: [
        { phrase: t('shell.connect.chatgpt.open'), detail: t('shell.connect.chatgpt.openDetail') },
        { phrase: t('shell.connect.chatgpt.paste') },
        { phrase: t('shell.connect.chatgpt.create') },
        { phrase: t('shell.connect.chatgpt.allow'), detail: t('shell.connect.chatgpt.allowDetail') },
      ] },
      { kind: 'code', label: t('shell.connect.serverUrl'), text: MCP_URL, what: 'url' },
    ],
  },
  // cursor.com/docs/context/mcp and its install-links page, read 2026-12-03; both redirect to docs.grok.com/build, which
  // names the product Grok Build and keeps the cursor:// install link: the server's JSON, base64, as `config`. The app's
  // own name is to be checked in the app (node connect-client-steps-drift).
  {
    id: 'cursor', name: 'Cursor', mark: Code, kind: t('shell.connect.kind.editor'),
    grant: /cursor/i,
    action: { kind: 'install', href: `cursor://anysphere.cursor-deeplink/mcp/install?name=windmill&config=${encodeURIComponent(btoa(JSON.stringify({ url: MCP_URL })))}` },
    guide: 'https://cursor.com/docs/context/mcp',
    blocks: [
      { kind: 'install', label: t('shell.connect.cursor.install'), note: t('shell.connect.cursor.installNote') },
      { kind: 'heading', text: t('shell.connect.byHand') },
      { kind: 'code', label: '~/.cursor/mcp.json', text: SERVERS_JSON, what: 'config' },
      { kind: 'line', text: t('shell.connect.cursor.byHandNote') },
    ],
  },
  // code.visualstudio.com/api/extension-guides/ai/mcp (the install link: the server's JSON with its name, URL-encoded) and
  // /docs/agents/reference/mcp-configuration (the Copilot user file and its mcpServers; .vscode/mcp.json belongs to the
  // Local harness, deprecated and removed in February 2027), read 2026-12-03.
  {
    id: 'vscode', name: 'VS Code', mark: Code, kind: t('shell.connect.kind.editor'),
    grant: /visual studio code|vs ?code/i,
    action: { kind: 'install', href: `vscode:mcp/install?${encodeURIComponent(JSON.stringify({ name: 'windmill', type: 'http', url: MCP_URL }))}` },
    guide: 'https://code.visualstudio.com/docs/agents/reference/mcp-configuration',
    blocks: [
      { kind: 'install', label: t('shell.connect.vscode.install'), note: t('shell.connect.vscode.installNote') },
      { kind: 'heading', text: t('shell.connect.byHand') },
      { kind: 'code', label: '~/.copilot/mcp-config.json', what: 'config',
        text: `{ "mcpServers": { "windmill": { "type": "http", "url": "${MCP_URL}", "tools": ["*"] } } }` },
    ],
  },
  // code.claude.com/docs/en/mcp, read 2026-12-03: the http transport's add command, then /mcp to sign in.
  {
    id: 'claude-code', name: 'Claude Code', mark: Terminal, kind: t('shell.connect.kind.terminal'),
    grant: /claude[\s-]*code/i,
    action: { kind: 'copy', text: `claude mcp add --transport http windmill ${MCP_URL}`, what: 'command' },
    guide: 'https://code.claude.com/docs/en/mcp',
    blocks: [
      { kind: 'code', label: t('shell.connect.terminal'), text: `claude mcp add --transport http windmill ${MCP_URL}`, what: 'command', command: true },
      { kind: 'line', text: t('shell.connect.claudeCode.signIn') },
    ],
  },
  // learn.chatgpt.com/docs/extend/mcp (developers.openai.com/codex/mcp redirects there), read 2026-12-03: codex mcp add
  // with --url, codex mcp login, and the config.toml the ChatGPT desktop app, the CLI and the IDE extension share.
  {
    id: 'codex', name: 'Codex', mark: Terminal, kind: t('shell.connect.kind.terminal'),
    grant: /codex/i,
    action: { kind: 'copy', text: `codex mcp add windmill --url ${MCP_URL}`, what: 'command' },
    guide: 'https://learn.chatgpt.com/docs/extend/mcp',
    blocks: [
      { kind: 'code', label: t('shell.connect.terminal'), text: `codex mcp add windmill --url ${MCP_URL}`, what: 'command', command: true },
      { kind: 'line', text: t('shell.connect.codex.signIn') },
      { kind: 'heading', text: t('shell.connect.byHand') },
      { kind: 'code', label: '~/.codex/config.toml', text: `[mcp_servers.windmill]\nurl = "${MCP_URL}"`, what: 'config' },
      { kind: 'line', text: t('shell.connect.codex.shared') },
    ],
  },
  // Any other client: the server speaks Streamable HTTP and signs in through OAuth 2.1 (a GET on /mcp answers 405).
  {
    id: 'other', name: t('shell.connect.other.name'), mark: Plug, kind: t('shell.connect.kind.other'),
    grant: null,
    action: { kind: 'copy', text: MCP_URL, what: 'url' },
    guide: null,
    blocks: [
      { kind: 'code', label: t('shell.connect.serverUrl'), text: MCP_URL, what: 'url' },
      { kind: 'line', text: t('shell.connect.other.transport') },
      { kind: 'code', label: t('shell.connect.serversJson'), text: SERVERS_JSON, what: 'config' },
    ],
  },
];

// Which client a grant is: the first whose names match the name it registered with, else Other.
export function clientOfGrant(grant) {
  return CLIENTS.find((client) => client.grant?.test(grant.name ?? '')) ?? CLIENTS.at(-1);
}
