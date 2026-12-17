// The file iOS reads before it opens a roadmap's link in the iPhone app (docs/foundation/roadmap-ios.md §4). iOS takes
// the first component an address matches, so the public gallery, which the iPhone does not carry, is left to the browser
// before a share address is claimed: a gallery opened from a share page keeps that page's path. A roadmap's own address
// is claimed on the site's root and on the Roadmap room's path too, where the web moves it in place, so the address a
// person copies from the browser opens the app as the one the backend built does.
export const ASSOCIATION_PATH = '.well-known/apple-app-site-association';

export function associationBody(team) {
  if (!/^[A-Z0-9]{10}$/.test(team)) throw new Error('APPLE_TEAM_ID must be the ten-character Apple team identifier.');
  return JSON.stringify({ applinks: { details: [{
    appIDs: [`${team}.works.windmill.app`],
    components: [
      { '/': '/t/*', '#': '/browse*', exclude: true },
      { '/': '/t/*' },
      { '/': '/', '#': '/app/t_*' },
      { '/': '/app/roadmap', '#': '/app/t_*' },
    ],
  }] } });
}

// The team is not in the repository, so a build given none writes no file rather than one that names another app.
export function appSiteAssociation(team) {
  const name = 'windmill:app-site-association';
  if (!team) return { name, generateBundle() { console.log('App site association: not written, APPLE_TEAM_ID is not set'); } };
  const source = associationBody(team);
  return { name, generateBundle() { this.emitFile({ type: 'asset', fileName: ASSOCIATION_PATH, source }); } };
}
