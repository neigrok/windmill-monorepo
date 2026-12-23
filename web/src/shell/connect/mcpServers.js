import { API_BASE } from '../apiBase.js';

const PUBLIC_ORIGIN = 'https://windmill.works';

// Windmill's MCP servers, one for each product an AI tool reaches, connected each by itself; Journal has none. `name` is
// what the server goes by in a tool's settings, so both can stand in one file. `url` is the public address on every build,
// a local one included, since a tool runs outside this browser and reaches the server the world reaches. It holds no
// secret, so it may be copied, put in a link or shown signed out.
export const MCP_SERVERS = [
  { product: 'roadmap', name: 'windmill-roadmap', url: `${PUBLIC_ORIGIN}/roadmap/mcp` },
  { product: 'gym', name: 'windmill-gym', url: `${PUBLIC_ORIGIN}/gym/mcp` },
];

// The products a sign-in for `resource` opens, by the rule the backend admits a token by (audienceMatches): the one whose
// server it names, both where it names the bare origin they share, and none for any other address. The servers are those of
// the backend this build asks, so a local one's sign-in names it by its own origin.
export function productsServed(resource, backend = API_BASE || PUBLIC_ORIGIN) {
  const named = canonicalResource(resource);
  return MCP_SERVERS.filter(({ url }) => named === backend || named === url.replace(PUBLIC_ORIGIN, backend)).map(({ product }) => product);
}

// The backend's canonicalResource: no fragment, the scheme and host in lower case, no `/` at the end. Its path keeps its case,
// and nothing else is made alike, as a URL parser would, since a token bound to an address the backend reads otherwise is
// refused.
function canonicalResource(uri) {
  return uri.replace(/#.*$/s, '').replace(/^.*?:\/\/[^/]*/s, (origin) => origin.toLowerCase()).replace(/\/+$/, '');
}
