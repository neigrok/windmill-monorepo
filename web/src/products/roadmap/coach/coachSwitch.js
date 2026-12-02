// A browser that asked for Coach: one key of its own storage, read once as the page loads. A browser that refuses storage
// asked for nothing.
function browserOptedIn() {
  try { return globalThis.localStorage?.getItem('windmill:roadmap-coach') === 'on'; }
  catch { return false; }
}

// Whether Roadmap Coach is on in this page: the build says so (VITE_ROADMAP_COACH set to `on`) or this browser opted in. Everything of
// Coach a person could see or reach branches on it where the room is composed, nowhere below; with it off the room is
// the one without Coach.
export const COACH_ON = import.meta.env?.VITE_ROADMAP_COACH === 'on' || browserOptedIn();
