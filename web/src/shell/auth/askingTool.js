// The tool behind an authorization request, named by where its answer goes. A tool registers under
// any name it likes, so that name is never shown.

const CLAUDE_CALLBACK = 'https://claude.ai/api/mcp/auth_callback';
const CHATGPT_CALLBACK = /^https:\/\/chatgpt\.com\/(connector_platform_oauth_redirect|connector\/oauth\/[\w-]+)$/;
const LOOPBACK_HOSTNAMES = ['localhost', '127.0.0.1', '[::1]'];
const loopback = ({ protocol, hostname }) => protocol === 'http:' && LOOPBACK_HOSTNAMES.includes(hostname);

export function askingTool(redirectUri) {
  let address;
  try { address = new URL(redirectUri); } catch { return null; }

  const { host } = address;
  const onThisComputer = loopback(address);

  if (redirectUri === CLAUDE_CALLBACK) return { name: 'Claude', host, onThisComputer };
  if (CHATGPT_CALLBACK.test(redirectUri)) return { name: 'ChatGPT', host, onThisComputer };
  return { name: host, host, onThisComputer };
}

// Whether a sign-in may return to `redirectUri`, by the account server's rule: the address as it was registered, but for the
// port of a tool on this computer, which may listen on another at each sign-in.
export function returnRegistered(registered, redirectUri) {
  const portless = (uri) => {
    const address = new URL(uri);
    if (loopback(address)) address.port = '';
    return address.href;
  };
  try { return registered.some((uri) => portless(uri) === portless(redirectUri)); } catch { return false; }
}
