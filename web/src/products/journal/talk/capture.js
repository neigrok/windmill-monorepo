// The browser's microphone for Talk (journal-talk.md §5.2): opened once the account's checks have passed, captured through an audio
// worklet with the browser's own processing off, and handed on as frames of 2,400 samples of 16-bit little-endian PCM, mono, 24 kHz,
// each with its energy. Audio is held in memory only, a frame at a time (INV-1). The audio context is made at the press, which is the
// gesture a browser lets it start in; one that will not start asks for one more press.

import { PauseRule } from '../domain/take.js';

const WORKLET = new URL('./pcmFrames.worklet.js', import.meta.url).href;
const littleEndian = new Uint8Array(new Uint16Array([1]).buffer)[0] === 1;

export class MicrophoneCapture {
  constructor({ media = () => globalThis.navigator?.mediaDevices, AudioContext = globalThis.AudioContext, report = () => {} } = {}) {
    Object.assign(this, { media, AudioContext, report });
    this.context = null;
    this.stream = null;
    this.node = null;
    this.listener = null;
    // Bumped by each acquire and each release, so an acquire that answers after it was let go, or after another began, is cancelled.
    this.attempt = 0;
  }

  // Whether this browser can capture audio for Talk at all.
  get supported() {
    return typeof this.AudioContext === 'function' && 'audioWorklet' in (this.AudioContext.prototype ?? {})
      && typeof this.media()?.getUserMedia === 'function';
  }

  // At the press: the context, made in the person's gesture so the browser lets it run, at 24 kHz where the browser makes one.
  prepare() {
    if (this.context !== null || !this.supported) return;
    try { this.context = new this.AudioContext({ sampleRate: 24_000, latencyHint: 'interactive' }); }
    catch { this.context = new this.AudioContext({ latencyHint: 'interactive' }); }
  }

  // Once every check on the account has passed: the microphone, asked of the browser, and the worklet that frames it, ready and not yet
  // listened to. Null when it is ready, or the browser's answer as the band says it: `microphone` blocked, `noMicrophone`,
  // `microphoneInUse`, `needsPress` for a context that will not start without another press, `unsupported` for a browser that cannot;
  // `cancelled` once a release let it go, its microphone stopped the moment the browser hands it over.
  async acquire() {
    if (!this.supported) return 'unsupported';
    this.prepare();
    const attempt = ++this.attempt;
    const current = () => attempt === this.attempt;
    let stream;
    try {
      stream = await this.media().getUserMedia({ audio: { channelCount: 1, echoCancellation: false, noiseSuppression: false, autoGainControl: false } });
    } catch (error) {
      if (!current()) return 'cancelled';
      this.release();
      if (['NotAllowedError', 'SecurityError'].includes(error?.name)) return 'microphone';
      if (['NotFoundError', 'OverconstrainedError'].includes(error?.name)) return 'noMicrophone';
      if (['NotReadableError', 'AbortError'].includes(error?.name)) return 'microphoneInUse';
      this.report('getUserMedia');
      return 'unsupported';
    }
    if (!current()) {
      for (const track of stream.getTracks()) track.stop();
      return 'cancelled';
    }
    for (const track of this.stream?.getTracks() ?? []) track.stop();
    this.stream = stream;
    if (this.context === null) return 'unsupported';
    try {
      await this.context.audioWorklet.addModule(WORKLET);
      if (!current()) return 'cancelled';
      let source;
      try { source = this.context.createMediaStreamSource(this.stream); }
      catch {
        // A context at 24 kHz the browser cannot join to the microphone's rate runs at the browser's own, which the worklet converts.
        await this.context.close();
        if (!current()) return 'cancelled';
        this.context = new this.AudioContext({ latencyHint: 'interactive' });
        await this.context.audioWorklet.addModule(WORKLET);
        if (!current()) return 'cancelled';
        source = this.context.createMediaStreamSource(this.stream);
      }
      this.node = new AudioWorkletNode(this.context, 'pcm-frames', { numberOfInputs: 1, numberOfOutputs: 0, channelCount: 1,
        channelCountMode: 'explicit', processorOptions: { rate: this.context.sampleRate } });
      this.node.port.onmessage = (event) => this.frame(event.data);
      this.node.onprocessorerror = () => {
        this.report('processor');
        this.stopped('failed');
      };
      source.connect(this.node);
    } catch {
      if (!current()) return 'cancelled';
      this.report('worklet');
      this.release();
      return 'unsupported';
    }
    if (this.context.state !== 'running') {
      try { await Promise.race([this.context.resume(), new Promise((resolve) => setTimeout(resolve, 1_000))]); }
      catch { /* A context the browser will not start stays suspended, which asks for one more press. */ }
      if (!current()) return 'cancelled';
    }
    if (this.context.state !== 'running') {
      this.release();
      return 'needsPress';
    }
    return null;
  }

  // The frames from now, and the capture's stop: the microphone taken by something else (`taken`), its device gone (`gone`) or the
  // capture failed (`failed`). A stop Talk asks for is none.
  listen(listener) {
    this.listener = listener;
    for (const track of this.stream?.getAudioTracks() ?? []) {
      track.onmute = () => this.stopped('taken');
      track.onended = () => this.stopped('gone');
    }
  }

  frame(buffer) {
    if (this.listener === null) return;
    const samples = new Int16Array(buffer);
    let bytes = new Uint8Array(buffer);
    if (!littleEndian) {
      const view = new DataView(new ArrayBuffer(buffer.byteLength));
      samples.forEach((sample, index) => view.setInt16(index * 2, sample, true));
      bytes = new Uint8Array(view.buffer);
    }
    this.listener({ kind: 'frame', bytes, energy: PauseRule.energy(samples) });
  }

  stopped(stop) {
    const listener = this.listener;
    this.release();
    listener?.({ kind: 'stopped', stop });
  }

  // Everything let go: an acquire under way cancelled, the microphone's tracks stopped, the worklet told to stop and the context closed.
  release() {
    this.attempt += 1;
    this.listener = null;
    for (const track of this.stream?.getTracks() ?? []) {
      track.onmute = null;
      track.onended = null;
      track.stop();
    }
    this.stream = null;
    if (this.node !== null) {
      this.node.port.onmessage = null;
      this.node.port.postMessage('stop');
      this.node.disconnect();
    }
    this.node = null;
    this.context?.close().catch(() => {});
    this.context = null;
  }
}
