<script lang="ts">
  import AddText from "./AddText.svelte";
  import { api } from "./api";
  import Dialog from "./Dialog.svelte";
  import Icon, { type IconName } from "./Icon.svelte";
  import MediaImport from "./MediaImport.svelte";
  import Podcast from "./Podcast.svelte";
  import YouTube from "./YouTube.svelte";

  let { language, name, onAdded, onPack, onClose }: {
    language: string;
    /** Of the language. */
    name: string;
    /** The library has something new. */
    onAdded: () => void;
    onPack: (file: File) => void;
    onClose: () => void;
  } = $props();

  type Way = "text" | "epub" | "url" | "media" | "podcast" | "youtube";
  let way = $state<Way | null>(null);
  let ytdlp = $state(false); // YouTube only when yt-dlp is installed (desktop)
  $effect(() => {
    api.ytdlpStatus().then((s) => (ytdlp = s.available)).catch(() => {});
  });

  const all: { id: Way; title: string; icon: IconName; text: string }[] = [
    { id: "text", title: "Text", icon: "text", text: "Paste or type it" },
    { id: "url", title: "Web article", icon: "article", text: "From its address" },
    { id: "epub", title: "Book", icon: "book", text: "An EPUB file" },
    { id: "media", title: "Audio or video", icon: "video", text: "A file, with or without subtitles or lyrics" },
    { id: "podcast", title: "Podcast", icon: "podcast", text: "Episodes of a feed" },
    { id: "youtube", title: "YouTube", icon: "video", text: "The subtitles of a video, as text" },
  ];
  const ways = $derived(all.filter((w) => ytdlp || w.id !== "youtube"));

  function pack(e: Event & { currentTarget: HTMLInputElement }, close: () => void) {
    const f = e.currentTarget.files?.[0];
    if (!f) return;
    close();
    onPack(f);
  }
  const focus = (el: HTMLElement) => el.querySelector<HTMLElement>("input, textarea")?.focus();
</script>

<Dialog title={way ? `Add ${all.find((w) => w.id === way)!.title.toLowerCase().replace("youtube", "from YouTube")} in ${name}` : `Add in ${name}`} width="32rem" {onClose} back={way ? () => (way = null) : undefined}>
  {#snippet children(close)}
    {@const done = () => { close(); onAdded(); }}
    {#if !way}
      <ul>
        {#each ways as w (w.id)}
          <li>
            <button class="quiet way" onclick={() => (way = w.id)}>
              <Icon name={w.icon} /><span><strong>{w.title}</strong><span class="small muted">{w.text}</span></span>
            </button>
          </li>
        {/each}
        <li>
          <label class="way">
            <Icon name="box" /><span><strong>Pack</strong><span class="small muted">Texts and recordings in one file (.alpack). You choose what to add.</span></span>
            <!-- No `accept`: Android and iOS don't know the type and would grey the file out. -->
            <input class="file" type="file" aria-label="Pack file" onchange={(e) => pack(e, close)} />
          </label>
        </li>
      </ul>
    {:else}
      <div {@attach focus}>
        {#if way === "media"}
          <MediaImport {language} onDone={done} />
        {:else if way === "podcast"}
          <Podcast {language} onDone={onAdded} />
        {:else if way === "youtube"}
          <YouTube {language} onDone={done} />
        {:else}
          <AddText {way} {language} onDone={done} />
        {/if}
      </div>
    {/if}
  {/snippet}
</Dialog>

<style>
  ul {
    list-style: none;
    margin: 0 calc(-1 * var(--sp-2));
    padding: 0;
  }
  li + li {
    border-top: 1px solid var(--border);
  }
  .way {
    position: relative;
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    width: 100%;
    min-height: 60px;
    padding: var(--sp-2);
    text-align: left;
    border-radius: var(--r-ctl);
    cursor: pointer;
  }
  @media (hover: hover) {
    .way:hover {
      background: var(--raised);
    }
  }
  .way:has(:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .way > span > span {
    display: block;
  }
  /* The whole row is the file button; it keeps the focus and the keyboard. */
  .file {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    cursor: pointer;
  }
</style>
