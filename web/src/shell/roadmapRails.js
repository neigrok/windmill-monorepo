// Where this build syncs roadmap (VITE_ROADMAP_RAILS): `shared`, the value unset, with gym and journal on the C++ server; `own`, on the roadmap service.
export function parsedRoadmapRails(value = 'shared') {
  if (value !== 'shared' && value !== 'own')
    throw new Error(`VITE_ROADMAP_RAILS is ${JSON.stringify(value)}, where roadmap syncs on the "shared" composition or on its "own" rails`);
  return value;
}

export const ROADMAP_RAILS = parsedRoadmapRails(import.meta.env?.VITE_ROADMAP_RAILS);
