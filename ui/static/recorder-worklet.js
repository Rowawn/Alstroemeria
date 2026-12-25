// AudioWorklet for `alst.ui.record` (SPEC §18.4): downmixes to mono, resamples to 16 kHz and posts 16-bit PCM chunks and a level.
class Recorder extends AudioWorkletProcessor {
  constructor() {
    super();
    this.ratio = sampleRate / 16000;
    this.pos = 0; // fractional position in the input, in input samples
    this.acc = 0;
    this.n = 0;
    this.out = [];
    this.peak = 0;
  }
  process(inputs) {
    const ch = inputs[0];
    if (!ch || !ch.length) return true;
    const len = ch[0].length;
    for (let i = 0; i < len; i++) {
      let s = 0;
      for (let c = 0; c < ch.length; c++) s += ch[c][i];
      s /= ch.length;
      // Box filter: average the input samples that fall into each 16 kHz output sample.
      this.acc += s;
      this.n++;
      this.pos += 1;
      if (this.pos >= this.ratio) {
        this.pos -= this.ratio;
        const v = this.acc / this.n;
        this.acc = 0;
        this.n = 0;
        this.peak = Math.max(this.peak, Math.abs(v));
        this.out.push(Math.max(-1, Math.min(1, v)) * 32767);
      }
    }
    if (this.out.length >= 1600) {
      const pcm = Int16Array.from(this.out);
      this.out = [];
      this.port.postMessage({ pcm, level: this.peak }, [pcm.buffer]);
      this.peak = 0;
    }
    return true;
  }
}
registerProcessor("alst-recorder", Recorder);
