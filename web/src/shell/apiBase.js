// In production the SPA and windmill_server share one host, so the base is empty and every request
// is relative. VITE_API_BASE_URL points a build elsewhere.

const configured = import.meta.env?.VITE_API_BASE_URL;

// An explicit empty string means same-origin; only an unset value falls back.
export const API_BASE = configured ?? (import.meta.env?.PROD ? '' : 'http://localhost:8088');
