// Gym's landing shows the consent page, whose words are the shell's: the picture holds a copy of them in every language.

import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { AVAILABLE_LOCALES } from '../../../../src/platform/i18n/index.js';

const catalog = (path) => JSON.parse(readFileSync(new URL(`../../../../src/${path}`, import.meta.url), 'utf8'));

for (const locale of AVAILABLE_LOCALES) {
  test(`${locale}: the picture of the connection says what the consent page says to Claude with Roadmap and Gym both on`, () => {
    const shell = { ...catalog(`shell/i18n/entry/${locale}.json`), ...catalog(`shell/i18n/${locale}.json`) };
    const landing = catalog(`products/gym/i18n/landing/${locale}.json`);
    const roadmap = catalog(`products/roadmap/i18n/entry/${locale}.json`)['roadmap.product.name'];
    const gym = catalog(`products/gym/i18n/entry/${locale}.json`)['gym.product.name'];
    const say = (key, args) => shell[key].replace(/\{(\w+)\}/g, (_, name) => args[name]);
    const acts = say('shell.list.series', { first: shell['shell.oauth.read'], rest: say('shell.list.pair', { first: shell['shell.oauth.change'], last: shell['shell.oauth.delete'] }) });
    const products = say('shell.list.pair', { first: roadmap, last: gym });

    assert.deepEqual(Object.fromEntries(Object.entries(landing).filter(([key]) => key.startsWith('gym.landing.connected.'))), {
      'gym.landing.connected.title': say('shell.oauth.title', { client: 'Claude' }),
      'gym.landing.connected.roadmap': roadmap,
      'gym.landing.connected.roadmapOpens': shell['shell.oauth.roadmapOpens'],
      'gym.landing.connected.gymOpens': shell['shell.oauth.gymOpens'],
      'gym.landing.connected.effect': `${say('shell.oauth.acts', { acts, products })} ${shell['shell.oauth.deletesForGood']}`,
      'gym.landing.connected.cancel': shell['shell.common.cancel'],
      'gym.landing.connected.allow': shell['shell.oauth.allow'],
    });
  });
}
