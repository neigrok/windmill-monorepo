import { offlineShell } from './scripts/offlineShell.js';
import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';
import { staticPageAssets } from './scripts/staticPageAssets.js';
import { appBoot } from './scripts/appBoot.js';
import { appSiteAssociation } from './scripts/appSiteAssociation.js';
import { BUILD_TARGET, catalogChunk, catalogImports } from './scripts/catalogs.js';
import { parsedRoadmapRails } from './src/products/roadmap/rails.js';

// https://vite.dev/config/
export default defineConfig({
  // staticPageAssets serves/emits /fonts.css and /chrome.css for the plain-HTML pages in public/,
  // which never enter the module graph the SPA entry gets its faces and its chrome from.
  // appBoot puts the room's ground into <head> before the bundle lands, so refreshing an app room
  // stops flashing the brand root's cream hero on the way to a dark canvas (scripts/appBoot.js).
  // The roadmap-rails plugin refuses a build whose VITE_ROADMAP_RAILS names no position, before it bundles a page that throws.
  plugins: [catalogImports(), react(), staticPageAssets(), appBoot(), offlineShell(), appSiteAssociation(process.env.APPLE_TEAM_ID),
    { name: 'roadmap-rails', configResolved: ({ env }) => { parsedRoadmapRails(env.VITE_ROADMAP_RAILS); } }],
  server: {
    port: 5173,
    open: false,
    // The web app imports the shared sync core and genesis legend from ../packages/api-contract, which
    // lives outside this Vite root. Allow the dev server to serve web/ and the packages/ dir
    // it reads from (the production build resolves these through Rollup regardless).
    fs: { allow: ['.', '../packages'] },
  },
  build: {
    target: BUILD_TARGET,
    // scripts/build-landing-shells.mjs reads the manifest to find each landing's own hashed chunk,
    // so a shell can preload it instead of leaving the visitor to watch it be discovered.
    manifest: true,
    rollupOptions: {
      output: {
        // Keep React in its own long-lived chunk so app-code changes don't bust
        // its cache. dagre lands in the layout worker's own chunk automatically.
        manualChunks(id) {
          const catalog = catalogChunk(id);
          if (catalog) return catalog;
          if (!id.includes('node_modules')) return;
          if (id.includes('node_modules/react')) return 'react';
        },
      },
    },
  },
});
