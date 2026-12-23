// The AI tools Connect sets up for one of Windmill's servers (mcpServers.js), in the page's order: the known clients
// (knownClients.js, their names and marks) and Other, the same ones for every server. Each has the kind of tool it is, its
// one action and the blocks its steps open into:
//   steps    an ordered list, each step a phrase and an optional detail
//   install  the client's own install link as the step's button, with what happens next
//   heading  a heading inside the steps
//   code     a block to copy: its label, its text, what it is (url, command or config) and whether it is a command
//   line     a sentence under a block
// The steps say what each vendor's own guide says; menus drift, so each client names its guide, and the comment above it
// the day it was read (node connect-client-steps-drift): read again, and rewrite, before trusting them. No key ever rides in
// an action or a link: each carries the server's name and its public address alone.

import { Plug } from 'lucide-react';
import { KNOWN_CLIENTS } from './knownClients.js';
import { t } from '../i18n/index.js';

const known = Object.fromEntries(KNOWN_CLIENTS.map((client) => [client.id, client]));

const serversJson = (name, url) => `{ "mcpServers": { "${name}": { "url": "${url}" } } }`;

export const clientsFor = ({ name, url }) => [
  // support.claude.com/en/articles/11175166, read 2026-12-03. Windmill registers clients on the fly and publishes no client
  // metadata document, so the OAuth client is Register automatically, not Claude's published identity.
  {
    ...known.claude, kind: t('shell.connect.kind.chat'),
    action: { kind: 'copy', text: url, what: 'url' },
    guide: 'https://support.claude.com/en/articles/11175166-getting-started-with-custom-connectors-using-remote-mcp',
    blocks: [
      { kind: 'steps', steps: [
        { phrase: t('shell.connect.claude.open'), detail: t('shell.connect.claude.openDetail') },
        { phrase: t('shell.connect.claude.add'), detail: t('shell.connect.claude.addDetail') },
        { phrase: t('shell.connect.claude.paste', { server: name }) },
        { phrase: t('shell.connect.claude.signIn'), detail: t('shell.connect.claude.signInDetail', { server: name }) },
      ] },
      { kind: 'code', label: t('shell.connect.serverUrl'), text: url, what: 'url' },
    ],
  },
  // developers.openai.com/apps-sdk/deploy/connect-chatgpt (the same text at /plugins/deploy/connect-chatgpt), read
  // 2026-12-03: ChatGPT Plugins, Add custom MCP server, Create as a plugin, then @ in a new chat.
  {
    ...known.chatgpt, kind: t('shell.connect.kind.chat'),
    action: { kind: 'copy', text: url, what: 'url' },
    guide: 'https://developers.openai.com/apps-sdk/deploy/connect-chatgpt',
    blocks: [
      { kind: 'steps', steps: [
        { phrase: t('shell.connect.chatgpt.open'), detail: t('shell.connect.chatgpt.openDetail') },
        { phrase: t('shell.connect.chatgpt.paste', { server: name }), detail: t('shell.connect.chatgpt.pasteDetail') },
        { phrase: t('shell.connect.chatgpt.create') },
        { phrase: t('shell.connect.chatgpt.allow'), detail: t('shell.connect.chatgpt.allowDetail', { server: name }) },
      ] },
      { kind: 'code', label: t('shell.connect.serverUrl'), text: url, what: 'url' },
    ],
  },
  // cursor.com/docs/context/mcp and its install-links page, read 2026-12-03; both redirect to docs.grok.com/build, which
  // names the product Grok Build and keeps the cursor:// install link: the server's JSON, base64, as `config`. The app's
  // own name is to be checked in the app (node connect-client-steps-drift).
  {
    ...known.cursor, kind: t('shell.connect.kind.editor'),
    action: { kind: 'install', href: `cursor://anysphere.cursor-deeplink/mcp/install?name=${name}&config=${encodeURIComponent(btoa(JSON.stringify({ url })))}` },
    guide: 'https://cursor.com/docs/context/mcp',
    blocks: [
      { kind: 'install', label: t('shell.connect.cursor.install'), note: t('shell.connect.cursor.installNote') },
      { kind: 'heading', text: t('shell.connect.byHand') },
      { kind: 'code', label: '~/.cursor/mcp.json', text: serversJson(name, url), what: 'config' },
      { kind: 'line', text: t('shell.connect.cursor.byHandNote', { server: name }) },
    ],
  },
  // code.visualstudio.com/api/extension-guides/ai/mcp (the install link: the server's JSON with its name, URL-encoded) and
  // /docs/agents/reference/mcp-configuration (the Copilot user file and its mcpServers; .vscode/mcp.json belongs to the
  // Local harness, deprecated and removed in February 2027), read 2026-12-03.
  {
    ...known.vscode, kind: t('shell.connect.kind.editor'),
    action: { kind: 'install', href: `vscode:mcp/install?${encodeURIComponent(JSON.stringify({ name, type: 'http', url }))}` },
    guide: 'https://code.visualstudio.com/docs/agents/reference/mcp-configuration',
    blocks: [
      { kind: 'install', label: t('shell.connect.vscode.install'), note: t('shell.connect.vscode.installNote') },
      { kind: 'heading', text: t('shell.connect.byHand') },
      { kind: 'code', label: '~/.copilot/mcp-config.json', what: 'config',
        text: `{ "mcpServers": { "${name}": { "type": "http", "url": "${url}", "tools": ["*"] } } }` },
    ],
  },
  // code.claude.com/docs/en/mcp, read 2026-12-03: the http transport's add command, then /mcp to sign in.
  {
    ...known['claude-code'], kind: t('shell.connect.kind.terminal'),
    action: { kind: 'copy', text: `claude mcp add --transport http ${name} ${url}`, what: 'command' },
    guide: 'https://code.claude.com/docs/en/mcp',
    blocks: [
      { kind: 'code', label: t('shell.connect.terminal'), text: `claude mcp add --transport http ${name} ${url}`, what: 'command', command: true },
      { kind: 'line', text: t('shell.connect.claudeCode.signIn', { server: name }) },
    ],
  },
  // learn.chatgpt.com/docs/extend/mcp (developers.openai.com/codex/mcp redirects there), read 2026-12-03: codex mcp add
  // with --url, codex mcp login, /mcp in the codex TUI to see its servers, and the config.toml the ChatGPT desktop app,
  // the CLI and the IDE extension share.
  {
    ...known.codex, kind: t('shell.connect.kind.terminal'),
    action: { kind: 'copy', text: `codex mcp add ${name} --url ${url}`, what: 'command' },
    guide: 'https://learn.chatgpt.com/docs/extend/mcp',
    blocks: [
      { kind: 'code', label: t('shell.connect.terminal'), text: `codex mcp add ${name} --url ${url}`, what: 'command', command: true },
      { kind: 'line', text: t('shell.connect.codex.signIn', { server: name }) },
      { kind: 'line', text: t('shell.connect.codex.check', { server: name }) },
      { kind: 'heading', text: t('shell.connect.byHand') },
      { kind: 'code', label: '~/.codex/config.toml', text: `[mcp_servers.${name}]\nurl = "${url}"`, what: 'config' },
      { kind: 'line', text: t('shell.connect.codex.shared') },
    ],
  },
  // Any other client: the server speaks Streamable HTTP and signs in through OAuth 2.1 (a GET on its address answers 405).
  {
    id: 'other', name: t('shell.connect.other.name'), mark: Plug, kind: t('shell.connect.kind.other'),
    action: { kind: 'copy', text: url, what: 'url' },
    guide: null,
    blocks: [
      { kind: 'code', label: t('shell.connect.serverUrl'), text: url, what: 'url' },
      { kind: 'line', text: t('shell.connect.other.transport') },
      { kind: 'code', label: t('shell.connect.serversJson'), text: serversJson(name, url), what: 'config' },
      { kind: 'line', text: t('shell.connect.other.approve') },
    ],
  },
];
