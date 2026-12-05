// The microphone's samples as the live door takes them (journal-talk.md §5.2): mono, 24 kHz, 16-bit, in frames of 2,400 samples,
// each posted to the page as it fills. A context that runs at another rate is brought to 24 kHz here, by linear interpolation.
// It runs in the audio rendering thread and keeps nothing but the frame being filled.
class PcmFrames extends AudioWorkletProcessor {
  constructor({ processorOptions }) {
    super();
    this.step = processorOptions.rate / 24_000;
    // Where the next output sample falls, in input samples from the start of the next block; from -1, the last sample before it.
    this.at = 0;
    this.last = 0;
    this.frame = new Int16Array(2_400);
    this.filled = 0;
    this.running = true;
    this.port.onmessage = (event) => { if (event.data === 'stop') this.running = false; };
  }

  process(inputs) {
    const input = inputs[0]?.[0];
    if (!this.running) return false;
    if (input === undefined || input.length === 0) return true;
    if (this.step === 1) {
      for (const sample of input) this.push(sample);
      return true;
    }
    let at = this.at;
    while (at < input.length - 1) {
      const whole = Math.floor(at);
      const before = whole < 0 ? this.last : input[whole];
      this.push(before + (input[whole + 1] - before) * (at - whole));
      at += this.step;
    }
    this.at = at - input.length;
    this.last = input[input.length - 1];
    return true;
  }

  push(sample) {
    const clamped = Math.max(-1, Math.min(1, sample));
    this.frame[this.filled] = Math.round(clamped < 0 ? clamped * 0x8000 : clamped * 0x7fff);
    this.filled += 1;
    if (this.filled < this.frame.length) return;
    this.port.postMessage(this.frame.buffer, [this.frame.buffer]);
    this.frame = new Int16Array(2_400);
    this.filled = 0;
  }
}

registerProcessor('pcm-frames', PcmFrames);
