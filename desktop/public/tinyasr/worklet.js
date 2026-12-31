/**
 * Microphone audio at the 16 kHz mono floats TinyASR hears.
 *
 * A real file on the app's own origin rather than a `blob:` URL, for the same
 * reason as `voice-worklet.js` beside it: `default-src 'self'` refuses a blob
 * worklet, silently, as a rejected `addModule`.
 *
 * The context runs at the *device's* rate and this resamples, because a 16 kHz
 * AudioContext over a 48 kHz input yields silence on some setups. Linear
 * interpolation over a 3-tap average when downsampling by two or more. Ported
 * from tinyasr's own demo (`web/index.html`, `openMic`), Apache-2.0.
 *
 * 640 samples is 40 ms: small enough to feel live.
 */
class Pcm16k extends AudioWorkletProcessor {
  constructor() {
    super();
    this.ratio = sampleRate / 16000;
    this.t = 0; // position into the next block, carried over
    this.prev = 0; // last sample of the previous block
    this.prevX = 0; // last smoothed sample of the previous block
    this.out = [];
  }

  process(inputs) {
    const c = inputs[0] && inputs[0][0];
    if (!c) return true;
    const r = this.ratio;
    const n = c.length;
    const x = new Float32Array(n);
    for (let j = 0; j < n; j++) {
      const a = j > 0 ? c[j - 1] : this.prev;
      const b = c[j];
      const d = j + 1 < n ? c[j + 1] : c[j];
      x[j] = r >= 2 ? (a + b + d) / 3 : b;
    }
    let t = this.t;
    while (t < n - 1) {
      const k = Math.floor(t);
      const f = t - k;
      const a = k < 0 ? this.prevX : x[k];
      this.out.push(a + (x[k + 1] - a) * f);
      t += r;
    }
    this.t = t - n;
    this.prev = c[n - 1];
    this.prevX = x[n - 1];
    if (this.out.length >= 640) {
      const o = Float32Array.from(this.out);
      this.out = [];
      this.port.postMessage(o, [o.buffer]);
    }
    return true;
  }
}
registerProcessor("pcm16k", Pcm16k);
