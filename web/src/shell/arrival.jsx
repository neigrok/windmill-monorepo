// What the document arrived with, read before React replaces it. A landing's first HTML is its whole page, drawn in the
// source language at build time (marketing/firstHtml.jsx): a landing stands on it while its code loads and
// keeps it, links and all, when the code cannot load (a failed chunk, a failed stylesheet, a session provider that
// throws), which reports once to Sentry as `landing-<page>` with no stack; anywhere else a crash is the boundary's own
// screen and report. And whether the person has moved the page since, so a shared section link never pulls away
// someone already reading.

import React from 'react';
import { reportError } from '../telemetry/beacon.js';
import { captureError } from '../telemetry/sentry.js';
import { SCREEN_HASH, readNavigation } from './navigation.js';
import { SOURCE_LOCALE } from '../platform/i18n/index.js';

const MOVES = ['wheel', 'touchstart', 'keydown', 'pointerdown'];
let arrived = null;
let moved = false;

// `pages` names each landing's address by the page its failure reports under. Call it before the first render. The boot
// named the landing this address draws (scripts/appBoot.js); a document that carries another page's first HTML stands on none.
export function keepArrival(root, pages) {
  const landing = document.documentElement.getAttribute('data-wm-landing');
  const carried = root.firstElementChild?.getAttribute('data-first-html');
  if (landing && carried === landing) arrived = { pathname: window.location.pathname, page: pages[landing], html: root.innerHTML };
  const stop = () => {
    moved = true;
    MOVES.forEach((type) => window.removeEventListener(type, stop, true));
  };
  MOVES.forEach((type) => window.addEventListener(type, stop, { capture: true, passive: true }));
}

export function movedSinceArrival() {
  return moved;
}

// The landing the document arrived on, while it still stands on that address.
function standing() {
  if (!arrived) return null;
  const { pathname, hash } = readNavigation();
  return pathname === arrived.pathname && !SCREEN_HASH.test(hash) ? arrived : null;
}

// The arrived landing's first HTML while the document still stands on its address, else null: what a route shows while
// its code loads, and what the app's outermost boundary leaves after a crash.
export function arrivedPage() {
  const page = standing();
  return page ? <div lang={SOURCE_LOCALE} dangerouslySetInnerHTML={{ __html: page.html }} /> : null;
}

// The first HTML the boot hid from a visitor in another language shows once the page draws in that language. A landing
// that draws after the boot stopped waiting (`data-wm-awaits-until`) had shown its English first, which reports once per
// page load, tagged with the language and the landing, under `i18n-landing-reveal-timeout`.
let reportedLateLanguage = false;
export function liftLanguageMark() {
  const html = document.documentElement;
  const locale = html.getAttribute('data-wm-awaits-language');
  const until = Number(html.getAttribute('data-wm-awaits-until'));
  html.removeAttribute('data-wm-awaits-language');
  html.removeAttribute('data-wm-awaits-until');
  const page = standing();
  if (!locale || !page || !(performance.now() > until) || reportedLateLanguage) return;
  reportedLateLanguage = true;
  captureError('i18n', 'i18n-landing-reveal-timeout', '', page.pathname, { locale, page: page.page });
}

// A landing the code cannot draw keeps its first HTML, shown at once even to a visitor the boot hid it from for its language.
export function reportCrash(error) {
  const page = standing();
  const html = document.documentElement;
  html.removeAttribute('data-wm-awaits-language');
  html.removeAttribute('data-wm-awaits-until');
  if (page) captureError('render', `landing-${page.page}`, '', page.pathname);
  else reportError(error, 'render');
}
