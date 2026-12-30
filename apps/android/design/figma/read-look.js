// Reads out of Figma what the theme copies: the colours, the type and the corners. LookTest holds the theme to them.
// It runs in Figma's plugin API with the file "Windmill · Design System" open, and it changes nothing there. What it
// returns is look.tsv beside it, to the letter. A row there is one of these:
//   colour   room, or "Every room"   name   by day   by night
//   type     style   weight   size   line   tracking
//   corners  part    each that the part and what lies in it have, the largest first
const PARTS = ['Row', 'Menu', 'Menu item', 'Field', 'Dialog', 'Snackbar'];
const WEIGHTS = { Regular: 400, Medium: 500, SemiBold: 600, 'Semi Bold': 600, Bold: 700 };

const collections = await figma.variables.getLocalVariableCollectionsAsync();
const rooms = collections.find(collection => collection.name === 'Android · Rooms');
const material = collections.find(collection => collection.name === 'Android · Material');
const page = figma.root.children.find(child => child.name === 'Android');
await figma.setCurrentPageAsync(page);

// A value may point at one of the brand's, whose modes are not ours: that one has to say the same in all of them.
async function colour(variable, modeName) {
  const collection = await figma.variables.getVariableCollectionByIdAsync(variable.variableCollectionId);
  const ours = collection.name.startsWith('Android · ');
  const mode = ours && collection.modes.find(({ name }) => name === modeName);
  const values = mode ? [variable.valuesByMode[mode.modeId]] : Object.values(variable.valuesByMode);
  const [value] = values;
  if (new Set(values.map(each => JSON.stringify(each))).size > 1) {
    throw new Error(`${variable.name} has several values, and none is said to be for ${modeName}`);
  }

  if (value.type === 'VARIABLE_ALIAS') return colour(await figma.variables.getVariableByIdAsync(value.id), modeName);

  const { r, g, b, a = 1 } = value;
  return '0x' + [a, r, g, b].map(part => Math.round(part * 255).toString(16).padStart(2, '0')).join('').toUpperCase();
}

const rows = [];
const roomVariables = await Promise.all(rooms.variableIds.map(id => figma.variables.getVariableByIdAsync(id)));
const byDay = roomVariables.filter(({ name }) => name.startsWith('light/'));

for (const { name: room } of rooms.modes) {
  for (const day of byDay) {
    const name = day.name.slice('light/'.length);
    const night = roomVariables.find(variable => variable.name === `dark/${name}`);
    rows.push(['colour', room, name, await colour(day, room), await colour(night, room)]);
  }
}

// Material's own names lead to a room's, and those are written above.
for (const id of material.variableIds) {
  const variable = await figma.variables.getVariableByIdAsync(id);
  const values = Object.values(variable.valuesByMode);
  if (values.every(value => rooms.variableIds.includes(value.id))) continue;

  rows.push(['colour', 'Every room', variable.name, await colour(variable, 'Light'), await colour(variable, 'Dark')]);
}

for (const style of await figma.getLocalTextStylesAsync()) {
  if (!style.name.startsWith('Android/')) continue;

  const name = style.name.slice('Android/'.length);
  const weight = WEIGHTS[style.fontName.style];
  const { fontSize: size, lineHeight: line, letterSpacing: tracking } = style;
  if (!weight) throw new Error(`${name} has the weight ${style.fontName.style}, which has no number here`);
  if (line.unit !== 'PIXELS' || tracking.unit !== 'PIXELS') throw new Error(`${name} is not measured in pixels`);

  rows.push(['type', name, weight, size, line.value, tracking.value.toFixed(2)]);
}

const drawn = page.findAllWithCriteria({ types: ['COMPONENT', 'COMPONENT_SET'] });
for (const part of PARTS) {
  const component = drawn.find(({ name }) => name === `🧩 Material · ${part}`);
  const variants = component.type === 'COMPONENT_SET' ? component.children : [component];
  const nodes = variants.flatMap(variant => [variant, ...variant.children]).filter(node => 'topLeftRadius' in node);
  const corners = nodes.flatMap(({ topLeftRadius, bottomLeftRadius }) => [topLeftRadius, bottomLeftRadius]);
  rows.push(['corners', part, ...[...new Set(corners)].filter(corner => corner > 0).sort((a, b) => b - a)]);
}

return rows.map(row => row.join('\t') + '\n').join('');
