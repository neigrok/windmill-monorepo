// The browser's microphone for Talk over a played browser: what an acquire answers once it was let go, and what a capture that fails
// while it listens tells.

import assert from 'node:assert/strict';
import test from 'node:test';
import { MicrophoneCapture } from '../../../../src/products/journal/talk/capture.js';

// A browser whose `getUserMedia` answers when the test allows it, with one live track a stream.
function playedBrowser() {
  const tracks = [];
  const asked = [];
  class Context {
    constructor() { this.state = 'running'; this.sampleRate = 24_000; this.audioWorklet = { addModule: async () => {} }; }
    createMediaStreamSource() { return { connect() {} }; }
    close() { this.state = 'closed'; return Promise.resolve(); }
    resume() { return Promise.resolve(); }
  }
  Context.prototype.audioWorklet = {};
  globalThis.AudioWorkletNode = class { constructor() { this.port = { postMessage() {} }; } disconnect() {} };
  const media = {
    getUserMedia: () => new Promise((resolve) => asked.push(() => {
      const track = { readyState: 'live', stop() { this.readyState = 'ended'; }, onmute: null, onended: null };
      tracks.push(track);
      resolve({ getTracks: () => [track], getAudioTracks: () => [track] });
    })),
  };
  return { tracks, allow: () => asked.shift()(), media: () => media, AudioContext: Context };
}

test('a microphone the browser hands over after the capture was let go is stopped at once, and the acquire answers cancelled', async () => {
  const browser = playedBrowser();
  const reports = [];
  const capture = new MicrophoneCapture({ media: browser.media, AudioContext: browser.AudioContext, report: (step) => reports.push(step) });
  capture.prepare();
  const letGo = capture.acquire();
  capture.release();
  const next = capture.acquire();
  browser.allow();
  browser.allow();
  assert.deepEqual([await letGo, await next], ['cancelled', null]);
  assert.deepEqual([browser.tracks.map((track) => track.readyState), capture.stream.getTracks()[0] === browser.tracks[1], reports], [['ended', 'live'], true, []]);
  capture.release();
  assert.deepEqual(browser.tracks.map((track) => track.readyState), ['ended', 'ended']);
});

test('a worklet that fails while it listens stops the capture as failed and is reported as the processor', async () => {
  const browser = playedBrowser();
  const reports = [];
  const capture = new MicrophoneCapture({ media: browser.media, AudioContext: browser.AudioContext, report: (step) => reports.push(step) });
  capture.prepare();
  const acquiring = capture.acquire();
  browser.allow();
  assert.equal(await acquiring, null);
  const heard = [];
  capture.listen((event) => heard.push(event));
  capture.node.onprocessorerror();
  assert.deepEqual([heard, reports, browser.tracks[0].readyState], [[{ kind: 'stopped', stop: 'failed' }], ['processor'], 'ended']);
});
