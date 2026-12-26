// `alst.ui.record` (SPEC §18.4): the host records, never the extension's sandbox. State for the overlay, and the capture itself.

import { api } from "../api";

export type Recording = { extId: string; extName: string; maxMs: number; elapsed: number; level: number; stopping: boolean };

/** The recording in progress, shown by RecordOverlay.svelte. */
export const recording = $state<{ current: Recording | null }>({ current: null });

let stopNow: (() => void) | null = null;
let cancelled = false;

/** Stop and keep what was recorded; before the microphone is there, there is nothing to keep. */
export function stopRecording() {
  if (stopNow) stopNow();
  else cancelled = true;
}

/** The page that asked for it is gone: stop, also when the microphone is still being opened, and keep nothing. */
export function cancelRecording(extId: string) {
  if (recording.current?.extId !== extId) return;
  cancelled = true;
  stopNow?.();
}

/** A 16 kHz mono 16-bit WAV file. */
export function wavOf(pcm: Int16Array): Uint8Array {
  const data = pcm.length * 2;
  const buf = new ArrayBuffer(44 + data);
  const v = new DataView(buf);
  const tag = (o: number, s: string) => [...s].forEach((c, i) => v.setUint8(o + i, c.charCodeAt(0)));
  tag(0, "RIFF");
  v.setUint32(4, 36 + data, true);
  tag(8, "WAVEfmt ");
  v.setUint32(16, 16, true);
  v.setUint16(20, 1, true);
  v.setUint16(22, 1, true);
  v.setUint32(24, 16000, true);
  v.setUint32(28, 32000, true);
  v.setUint16(32, 2, true);
  v.setUint16(34, 16, true);
  tag(36, "data");
  v.setUint32(40, data, true);
  new Int16Array(buf, 44).set(pcm);
  return new Uint8Array(buf);
}

export const MAX_RECORD_MS = 60_000;

export function concat(chunks: Int16Array[]): Int16Array {
  const out = new Int16Array(chunks.reduce((n, c) => n + c.length, 0));
  let at = 0;
  for (const c of chunks) {
    out.set(c, at);
    at += c.length;
  }
  return out;
}

/**
 * Record from the microphone until `maxMs` (at most a minute) or Stop, then store the WAV through the core.
 * Resolves with `{recordingId, durationMs}`; rejects if the microphone can't be used or another recording is running.
 */
export async function record(extId: string, extName: string, maxMs: number, source: unknown = {}): Promise<{ recordingId: string; durationMs: number }> {
  if (recording.current) throw new Error("another recording is already in progress");
  const limit = Math.min(Math.max(Number(maxMs) || MAX_RECORD_MS, 500), MAX_RECORD_MS);
  recording.current = { extId, extName, maxMs: limit, elapsed: 0, level: 0, stopping: false };
  cancelled = false;
  const go = () => {
    if (cancelled) throw new Error("the recording was stopped");
  };
  let stream: MediaStream | undefined;
  let ctx: AudioContext | undefined;
  const chunks: Int16Array[] = [];
  try {
    if (!navigator.mediaDevices?.getUserMedia) throw new Error("this device's webview cannot record audio");
    stream = await navigator.mediaDevices.getUserMedia({
      audio: { channelCount: 1, echoCancellation: false, noiseSuppression: false, autoGainControl: true },
    });
    go();
    ctx = new AudioContext();
    const src = ctx.createMediaStreamSource(stream);
    const onChunk = (pcm: Int16Array, level: number) => {
      chunks.push(pcm);
      if (recording.current) recording.current.level = level;
    };
    try {
      await ctx.audioWorklet.addModule("/recorder-worklet.js");
      const node = new AudioWorkletNode(ctx, "alst-recorder", { numberOfOutputs: 0 });
      node.port.onmessage = (e) => onChunk(e.data.pcm, e.data.level);
      src.connect(node);
    } catch {
      // No AudioWorklet here: the older ScriptProcessor does the same job on the main thread.
      const proc = ctx.createScriptProcessor(4096, 1, 1);
      const ratio = ctx.sampleRate / 16000;
      proc.onaudioprocess = (e) => {
        const input = e.inputBuffer.getChannelData(0);
        const n = Math.floor(input.length / ratio);
        const out = new Int16Array(n);
        let peak = 0;
        for (let i = 0; i < n; i++) {
          let s = 0;
          const a = Math.floor(i * ratio);
          const b = Math.max(a + 1, Math.floor((i + 1) * ratio));
          for (let j = a; j < b; j++) s += input[j];
          const v = s / (b - a);
          peak = Math.max(peak, Math.abs(v));
          out[i] = Math.max(-1, Math.min(1, v)) * 32767;
        }
        onChunk(out, peak);
      };
      src.connect(proc);
      proc.connect(ctx.destination);
    }
    go();
    const started = performance.now();
    await new Promise<void>((resolve) => {
      const tick = setInterval(() => {
        const cur = recording.current;
        if (!cur) return resolve();
        cur.elapsed = performance.now() - started;
        if (cur.elapsed >= limit) done();
      }, 100);
      const done = () => {
        clearInterval(tick);
        stopNow = null;
        resolve();
      };
      stopNow = done;
    });
    go();
    const pcm = concat(chunks);
    if (pcm.length < 1600) throw new Error("nothing was recorded");
    return await api.saveRecording(extId, wavOf(pcm), source);
  } finally {
    stream?.getTracks().forEach((t) => t.stop());
    await ctx?.close().catch(() => {});
    stopNow = null;
    recording.current = null;
  }
}
