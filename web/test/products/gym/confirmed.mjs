import { gym as registry } from '../../platform/sync/registries.js';

// A record as the server confirmed it: `fields` are plain values, stamped in `f` except the serial
// fields, which the server numbers in `v`.
export function confirmed(t, id, fields, { rc = 1000 } = {}) {
  const stamp = '1:0:srv';
  const type = registry.type(t);
  const serial = Object.entries(fields).filter(([name]) => type.field(name).kind === 'serial');
  const stamped = Object.entries(fields).filter(([name]) => type.field(name).kind !== 'serial');
  return { t, id, ...(type.hasBorn ? { born: stamp } : {}), ...(type.life ? { life: ['alive', stamp] } : {}), rc, ru: rc,
    f: Object.fromEntries(stamped.map(([name, value]) => [name, [value, stamp]])),
    ...(serial.length ? { v: Object.fromEntries(serial) } : {}) };
}
