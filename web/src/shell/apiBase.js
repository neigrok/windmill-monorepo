// In production the SPA and windmill_server share one host, so the base is empty and every request
// is relative. VITE_API_BASE_URL points a build elsewhere.

const configured = import.meta.env?.VITE_API_BASE_URL;

// An explicit empty string means same-origin; only an unset value falls back.
export const API_BASE = configured ?? (import.meta.env?.PROD ? '' : 'http://localhost:8088');

// Where the roadmap service answers its own paths, `/roadmap/v1`, `/v1/trees`, `/v1/gallery` and `/og`: the same host, where Caddy routes them.
export const ROADMAP_API_BASE = import.meta.env?.VITE_ROADMAP_API_BASE_URL ?? API_BASE;
