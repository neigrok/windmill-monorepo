// Coach's page on a phone stands on its room's own address with one more segment, `#/app/<treeId>/coach`, and `?step=<id>`
// on it names the step the conversation is about. The room beneath keeps the address without the segment, so the route
// table and the room's step address read a Coach page as the room it stands over.

const ON_COACH = /^(#\/(?:app|t)\/[^/?]+)\/coach(?=$|\?)/;
const ON_ROOM = /^(#\/(?:app|t)\/[^/?]+)(?=$|\?)/;

export function onCoachPage(hash) {
  return ON_COACH.test(hash);
}

// The room's hash under a Coach page's, and any other hash as it is.
export function roomHashOf(hash) {
  return hash.replace(ON_COACH, '$1');
}

// The Coach page's hash over a room's, or null where the room has no hash of its own to stand on, as a share opened by
// its path has none.
export function coachHashOf(hash) {
  const room = roomHashOf(hash);
  return ON_ROOM.test(room) ? room.replace(ON_ROOM, '$1/coach') : null;
}
