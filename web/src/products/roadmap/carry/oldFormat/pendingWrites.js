import { compareHlc, parseHlc } from '../../model/ProgressMarks.js';
import { TREE_REGISTERS } from './lattice.js';

const SECTIONS = ['nodes', 'edges', 'kinds', 'marks'];

const rowId = (section, row) => (section === 'edges' ? [row.from, row.to] : row.id ?? row.node);
const stampKey = (section, id, field) => JSON.stringify([section, id, field]);
const registerKey = (name) => stampKey(name, '', 'at');
const isStamp = (field, value) => (field.endsWith('At') || field === 'at') && typeof value === 'string';

export function writeStamps(frame = {}) {
  const stamps = {};
  for (const section of SECTIONS) {
    for (const row of frame?.[section] ?? []) {
      const id = rowId(section, row);
      for (const [field, stamp] of Object.entries(row)) {
        if (isStamp(field, stamp)) stamps[stampKey(section, id, field)] = stamp;
      }
    }
  }
  for (const name of TREE_REGISTERS) if (frame?.[name]?.at) stamps[registerKey(name)] = frame[name].at;
  return stamps;
}

// The part of a row whose registers `keeps` answers for; a mark is one register, so it stands or goes whole.
function rowWrites(section, row, keeps) {
  const id = rowId(section, row);
  if (section === 'marks') return keeps(stampKey(section, id, 'at'), row.at) ? row : null;
  const part = section === 'edges' ? { from: row.from, to: row.to } : { id: row.id };
  let kept = false;
  for (const [field, stamp] of Object.entries(row)) {
    if (!isStamp(field, stamp) || !keeps(stampKey(section, id, field), stamp)) continue;
    part[field] = stamp;
    const register = field.slice(0, -2);
    if (register in row) part[register] = row[register];
    kept = true;
  }
  return kept ? part : null;
}

// The part of a frame whose registers `keeps` answers for: what one writer wrote, or what a discard leaves.
export function frameWrites(frame = {}, keeps) {
  const part = {};
  for (const section of SECTIONS) {
    if (!frame?.[section]) continue;
    part[section] = frame[section].map((row) => rowWrites(section, row, keeps)).filter(Boolean);
  }
  for (const name of TREE_REGISTERS) if (frame?.[name]?.at && keeps(registerKey(name), frame[name].at)) part[name] = frame[name];
  return part;
}

export function unconfirmedStamps(stamps, confirmed) {
  return Object.fromEntries(Object.entries(stamps).filter(([key, stamp]) =>
    !confirmed[key] || compareHlc(parseHlc(stamp), parseHlc(confirmed[key])) > 0));
}
