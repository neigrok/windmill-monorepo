#!/usr/bin/env node
// A page of the web app opened in a real browser, signed out: Chromium through Playwright from web/'s own dependencies, with
// no cookie, as a person who was handed a link opens it. It waits until the page's text holds every word asked for or says
// the roadmap could not load, saves what it showed, and prints one JSON line: the words it found and whether it failed.
// Run: node tools/roadmap-e2e/page.mjs <url> <screenshot path> '<words as a JSON array>'

import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const [url, picture, given = '[]'] = process.argv.slice(2);
const words = JSON.parse(given);
const repo = fileURLToPath(new URL('../../', import.meta.url));
const { chromium } = createRequire(`${repo}web/package.json`)('playwright');

const browser = await chromium.launch();
try {
  const page = await (await browser.newContext({ viewport: { width: 1280, height: 800 } })).newPage();
  await page.goto(url, { waitUntil: 'domcontentloaded', timeout: 90_000 });
  const settled = (expected) => {
    const text = document.body?.innerText ?? '';
    return text.includes('Couldn’t load this roadmap') || expected.every((word) => text.includes(word));
  };
  await page.waitForFunction(settled, words, { timeout: 90_000 }).catch(() => {});
  const text = await page.evaluate(() => document.body?.innerText ?? '');
  await page.screenshot({ path: picture });
  console.log(JSON.stringify({ found: words.filter((word) => text.includes(word)), failed: text.includes('Couldn’t load this roadmap') }));
} finally {
  await browser.close();
}
