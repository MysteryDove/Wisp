<script lang="ts">
  import "@fontsource-variable/geist";
  import { onMount } from "svelte";
  import { isTauri } from "@tauri-apps/api/core";
  import { emitTo } from "@tauri-apps/api/event";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { READY, UPDATE, captionSettings, copy, type CaptionSnapshot } from "$lib/CaptionOverlay";

  let view = $state.raw<CaptionSnapshot>({
    ...captionSettings(null), running: false, locked: false, locale: "en", rows: [],
  });
  const t = $derived(copy[view.locale]);
  // Snapping to whole lines avoids half-visible glyphs at the top during a resize
  // or a long streaming utterance. It works on WebView2 versions before CSS round().
  let available = $state(0);
  const line = $derived(Math.floor(view.size * 1.5));
  const height = $derived(Math.floor(available / line) * line);

  onMount(() => {
    if (!isTauri()) return;
    const win = getCurrentWindow();
    const listener = win.listen<CaptionSnapshot>(UPDATE, ({ payload }) => view = payload);
    void listener.then(async () => {
      await emitTo("main", READY);
      await win.show();
    }).catch(() => win.close());
    return () => { void listener.then((unlisten) => unlisten()); };
  });

  function close() {
    if (isTauri()) void getCurrentWindow().close();
  }

  function drag(event: MouseEvent, resize = false) {
    if (event.button !== 0 || !isTauri()) return;
    const win = getCurrentWindow();
    if (resize) void win.startResizeDragging("SouthEast");
    else void win.startDragging();
  }
</script>

<svelte:window onkeydown={(event) => { if (event.key === "Escape") close(); }} />

<main lang={view.locale} style:--alpha={view.opacity / 100} style:--size={view.size + "px"}>
  <header>
    <div class="move" role="presentation" title={t.move} onmousedown={(event) => drag(event)}>
      <div class="status" class:live={view.running}>
        <span class="dot"></span>
        {view.running ? t.live : view.rows.length ? t.ended : t.title}
      </div>
      {#if !view.locked}
        <svg class="handle" width="29" height="10" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-dasharray=".1 5" aria-hidden="true">
          <path d="M2 2h26M2 8h26" />
        </svg>
      {/if}
    </div>
    {#if !view.locked}
      <button class="close" aria-label={t.close} title={t.close} onclick={close}>
        <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" aria-hidden="true">
          <path d="M4 4l8 8M12 4l-8 8" />
        </svg>
      </button>
    {:else}
      <span class="locked">{t.locked}</span>
    {/if}
  </header>
  <div class="space" bind:clientHeight={available}>
    <div class="captions" role="log" aria-label={t.title} style:height={height + "px"} style:line-height={line + "px"}>
      {#each view.rows as row (row.key)}
        <div class="turn" class:draft={row.draft}>
          {#if row.label}
            <span class="name" style:color={row.color} title={row.label}>{row.label}</span>
          {/if}
          <div class="words"><span dir="auto">{row.text}</span></div>
        </div>
      {:else}
        <div class="empty">{view.running ? t.listening : t.idle}</div>
      {/each}
    </div>
  </div>
  {#if !view.locked}
    <div class="resize" role="presentation" title={t.resize} onmousedown={(event) => drag(event, true)}>
      <svg width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true">
        <path d="M4 12l8-8m-3 9l4-4"/>
      </svg>
    </div>
  {/if}
</main>

<style>
  :global(body) { margin: 0; background: transparent; overflow: hidden; }
  main {
    box-sizing: border-box;
    height: 100dvh;
    padding: 0 18px 14px;
    display: flex;
    flex-direction: column;
    position: relative;
    border: 1px solid #ffffff29;
    border-radius: 16px;
    background: rgb(22 21 20 / var(--alpha));
    color: #fffcf6;
    font-family: "Geist Variable", "Segoe UI", "Microsoft YaHei UI", "Yu Gothic UI", sans-serif;
    text-shadow: 0 1px 4px #0009;
    user-select: none;
    -webkit-user-select: none;
  }
  header, .move, .status { display: flex; align-items: center; }
  header {
    flex: none;
    margin: 0 -10px 0 0;
    font-size: 12px;
    font-weight: 550;
    color: #e4dfd9;
  }
  .move { height: 36px; flex: 1; cursor: grab; }
  .move:active { cursor: grabbing; }
  .status { gap: 8px; }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: #b7aea4; }
  .live .dot { background: #93e6ab; box-shadow: 0 0 0 3px #93e6ab1f; }
  .handle { position: absolute; left: 50%; transform: translateX(-50%); opacity: .48; }
  .locked { padding-right: 8px; }
  .close, .resize {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    color: inherit;
    opacity: .7;
  }
  .close { border: 0; border-radius: 8px; background: transparent; cursor: pointer; padding: 0; }
  .close:hover { background: #ffffff20; opacity: 1; }
  .resize { position: absolute; bottom: 0; right: 0; cursor: nwse-resize; }
  .resize:hover { opacity: 1; }
  .space { display: flex; align-items: center; flex: 1; min-height: 0; }
  .captions { flex: 1; font-size: var(--size); font-weight: 500; }
  /* Keep the newest words visible even when one long streaming turn fills the window. */
  .captions, .words {
    display: flex;
    flex-direction: column;
    justify-content: flex-end;
    overflow: hidden;
  }
  .turn { display: flex; align-items: flex-start; gap: .6em; flex: none; max-height: 100%; }
  .name {
    flex: none;
    max-width: 27%;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: .8em;
    font-weight: 650;
  }
  .words { max-height: 100%; overflow-wrap: anywhere; }
  .words span { flex: none; }
  .draft .words { color: #e4e0db; }
  .draft .words span::after {
    display: inline-block;
    content: "";
    vertical-align: -.06em;
    width: 2px;
    height: .85em;
    margin-left: .15em;
    background: #ffb18e;
  }
  .empty { margin: auto; text-align: center; color: #ddd8d1; }
</style>
