// An OAuth `scope` is words of the form `<product>:<level>`, parted by spaces. No level holds another, and a word naming a
// product or a level this build does not know opens nothing. A row is a product and its levels, in the order they are shown
// and written whatever order the scope names them in.

const AGENT_PRODUCTS = ['roadmap', 'gym']; // those whose tools an agent can be given
const LEVELS = ['read', 'write', 'delete'];
const EVERYTHING = AGENT_PRODUCTS.map((product) => ({ product, levels: LEVELS }));

// What a stored scope opens.
export function rowsOpened(scope) {
  const words = scope.split(/\s+/);
  return AGENT_PRODUCTS
    .map((product) => ({ product, levels: LEVELS.filter((level) => words.includes(`${product}:${level}`)) }))
    .filter(({ levels }) => levels.length > 0);
}

// What a sign-in asks for: everything where it names nothing in particular.
export function rowsAsked(scope) {
  return scope.trim() === '' ? EVERYTHING : rowsOpened(scope);
}

export function writtenScope(rows) {
  return rows.flatMap(({ product, levels }) => levels.map((level) => `${product}:${level}`)).join(' ');
}
