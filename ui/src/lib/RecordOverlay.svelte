<script lang="ts">
  import { recording, stopRecording } from "./ext/record.svelte";

  const cur = $derived(recording.current);
  const clock = (ms: number) => `${Math.floor(ms / 60000)}:${String(Math.floor(ms / 1000) % 60).padStart(2, "0")}`;
</script>

{#if cur}
  <div class="rec" role="status" aria-live="polite">
    <span class="dot" aria-hidden="true"></span>
    <strong>{cur.extName}</strong> is recording
    <span class="time">{clock(cur.elapsed)} / {clock(cur.maxMs)}</span>
    <span class="meter" aria-hidden="true"><span style={`width: ${Math.min(100, Math.round(cur.level * 140))}%`}></span></span>
    <button onclick={stopRecording}>Stop</button>
  </div>
{/if}

<style>
  .rec {
    position: fixed;
    top: 0;
    left: 0;
    right: 0;
    z-index: 1000;
    display: flex;
    align-items: center;
    gap: 0.7rem;
    padding: 0.5rem 1rem;
    background: #b3261e;
    color: #fff;
  }
  .dot {
    width: 0.7rem;
    height: 0.7rem;
    border-radius: 50%;
    background: #fff;
    animation: blink 1s infinite;
  }
  @keyframes blink {
    50% {
      opacity: 0.25;
    }
  }
  .time {
    font-variant-numeric: tabular-nums;
  }
  .meter {
    flex: 1;
    height: 0.5rem;
    background: rgb(255 255 255 / 0.3);
    border-radius: 0.25rem;
    overflow: hidden;
    max-width: 14rem;
  }
  .meter > span {
    display: block;
    height: 100%;
    background: #fff;
  }
  button {
    background: #fff;
    color: #b3261e;
    border: none;
    border-radius: 6px;
    padding: 0.35rem 1rem;
    font-weight: 600;
    min-height: 2.2rem;
  }
</style>
