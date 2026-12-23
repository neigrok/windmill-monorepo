// The tool behind an authorization request, named by where its answer goes. A tool registers under
// any name it likes, so that name is never shown.

const CLAUDE_CALLBACK = 'https://claude.ai/api/mcp/auth_callback';
const CHATGPT_CALLBACK = /^https:\/\/chatgpt\.com\/(connector_platform_oauth_redirect|connector\/oauth\/[\w-]+)$/;
const LOOPBACK_HOSTNAMES = ['localhost', '127.0.0.1', '[::1]'];

export function askingTool(redirectUri) {
  let address;
  try { address = new URL(redirectUri); } catch { return null; }

  const { host, hostname, protocol } = address;
  const onThisComputer = protocol === 'http:' && LOOPBACK_HOSTNAMES.includes(hostname);

  if (redirectUri === CLAUDE_CALLBACK) return { name: 'Claude', host, onThisComputer };
  if (CHATGPT_CALLBACK.test(redirectUri)) return { name: 'ChatGPT', host, onThisComputer };
  return { name: host, host, onThisComputer };
}
