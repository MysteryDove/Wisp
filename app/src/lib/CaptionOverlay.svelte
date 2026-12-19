<script lang="ts">
  import { onMount } from "svelte";
  import { isTauri } from "@tauri-apps/api/core";
  import { emitTo, listen, TauriEvent } from "@tauri-apps/api/event";
  import { currentMonitor, getCurrentWindow } from "@tauri-apps/api/window";
  import { WebviewWindow } from "@tauri-apps/api/webviewWindow";
  import Modal from "$lib/Modal.svelte";
  import { i18n } from "$lib/i18n.svelte";
  import { speakerName } from "$lib/speakers";
  import {
    CAPTIONS, READY, UPDATE, captionRows, captionSettings, copy, placement,
    type CaptionSegment, type CaptionSnapshot,
  } from "./CaptionOverlay";

  let {
    segments,
    running,
    vertical = false,
    label = (s) => speakerName(s, {}, i18n.t.library.you, i18n.t.library.them),
  }: {
    segments: CaptionSegment[];
    running: boolean;
    vertical?: boolean;
    label?: (segment: CaptionSegment) => string;
  } = $props();

  const key = "wisp.captionAppearance";
  function loadSettings() {
    try { return captionSettings(localStorage.getItem(key)); }
    catch { return captionSettings(null); }
  }
  const t = $derived(copy[i18n.locale]);
  let settings = $state(loadSettings());
  let child = $state.raw<WebviewWindow | null>(null);
  let ready = $state(0);
  let busy = $state(true);
  let locked = $state(false);
  let open = $state(false);
  let error = $state("");

  function failed(reason: unknown) {
    error = String(reason);
    open = true;
  }

  function reset() {
    child = null;
    ready = 0;
    locked = false;
    busy = false;
  }

  onMount(() => {
    if (!isTauri()) return;

    const listeners = [
      getCurrentWindow().listen(READY, () => ready++),
      listen(TauriEvent.WINDOW_DESTROYED, reset, { target: { kind: "Window", label: CAPTIONS } }),
    ];
    // Reattach on a main-webview reload, with the mouse always available.
    void Promise.all(listeners).then(async () => {
      child = await WebviewWindow.getByLabel(CAPTIONS);
      if (child) {
        await child.setIgnoreCursorEvents(false);
        ready++;
      }
    }).catch(failed).finally(() => busy = false);
    return () => listeners.forEach(async (listener) => (await listener)());
  });

  $effect(() => {
    try { localStorage.setItem(key, JSON.stringify(settings)); }
    catch { /* Appearance can still change for this session. */ }
  });

  // Wait for the receiving listener, including on an overlay reload. Reading the label
  // callback here also tracks changes to speaker aliases even after the meeting ends.
  $effect(() => {
    if (!child || !ready) return;
    const snapshot: CaptionSnapshot = {
      ...settings, running, locked, locale: i18n.locale, rows: captionRows(segments, settings.lines, label),
    };
    void emitTo(CAPTIONS, UPDATE, snapshot).catch(failed);
  });

  async function toggle() {
    if (busy) return;
    busy = true;
    error = "";
    try {
      if (child) {
        await child.close();
        return; // Keep the toggle disabled until native destruction.
      }
      const monitor = await currentMonitor();
      // Independent of the main window so minimizing Wisp leaves captions visible.
      child = new WebviewWindow(CAPTIONS, {
        url: "overlay",
        title: "Wisp · " + t.title,
        ...(monitor ? placement(monitor.workArea, monitor.scaleFactor) : { center: true, width: 800, height: 192 }),
        minWidth: 320,
        minHeight: 122,
        decorations: false,
        transparent: !navigator.platform.startsWith("Mac"),
        shadow: false,
        resizable: true,
        alwaysOnTop: true,
        skipTaskbar: true,
        dragDropEnabled: false,
        focus: false,
        visible: false,
      });
      void child.once("tauri://created", () => busy = false);
      void child.once("tauri://error", ({ payload }) => {
        reset();
        failed(payload);
      });
    } catch (e) {
      busy = false;
      failed(e);
    }
  }

  async function clickThrough(event: Event & { currentTarget: HTMLInputElement }) {
    // Only show a check after the platform confirms that mouse input changed.
    event.currentTarget.checked = locked;
    if (!child || busy) return;
    const target = child;
    busy = true;
    error = "";
    try {
      await target.setIgnoreCursorEvents(!locked);
      if (child === target) locked = !locked;
    } catch (e) {
      failed(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="controls" class:vertical>
  <button
    class="tool" disabled={busy} title={child ? t.close : t.open}
    aria-label={child ? t.close : t.open} aria-pressed={!!child} onclick={toggle}
  >
    <svg width="19" height="19" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true">
      <rect x="2" y="4" width="20" height="16" rx="4" />
      <path d="M10 10a2.25 2.25 0 0 0-4 1.4v1.2A2.25 2.25 0 0 0 10 14m8-4a2.25 2.25 0 0 0-4 1.4v1.2a2.25 2.25 0 0 0 4 1.4"/>
    </svg>
    <span>{t.title}</span>
  </button>
  <button class="tool" title={t.settings} aria-label={t.settings} aria-haspopup="dialog" onclick={() => open = true}>
    <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true">
      <path d="M3 7h3m6 0h9M3 17h9m6 0h3"/><circle cx="9" cy="7" r="3"/><circle cx="15" cy="17" r="3"/>
    </svg>
    <span>{t.settings}</span>
  </button>
</div>

<Modal bind:open title={t.settings}>
  <label>{t.size} <output>{settings.size} px</output>
    <input type="range" min="16" max="44" bind:value={settings.size} />
  </label>
  <label>{t.opacity} <output>{settings.opacity}%</output>
    <input type="range" min="25" max="100" bind:value={settings.opacity} />
  </label>
  <label>{t.lines} <output>{settings.lines}</output>
    <input type="range" min="1" max="3" bind:value={settings.lines} />
  </label>
  <label class="lock">{t.locked}
    <input type="checkbox" disabled={busy || !child} checked={locked} onchange={clickThrough} />
  </label>
  <p>{t.help}</p>
  {#if error}<p role="alert">{t.error} · {error}</p>{/if}
  <button class="toggle" disabled={busy} onclick={toggle}>{child ? t.close : t.open}</button>
</Modal>

<style>
  .controls { display: flex; gap: 3px; }
  .vertical { flex-direction: column; }
  button {
    border: none;
    background: transparent;
    color: var(--muted);
    font: 500 13px var(--font-sans);
    cursor: pointer;
    border-radius: 9px;
  }
  .tool {
    display: flex;
    align-items: center;
    justify-content: center;
    min-width: 32px;
    height: 36px;
    padding: 0;
  }
  .tool span { display: none; }
  :global(.rail.expanded) .tool { justify-content: flex-start; gap: 11px; padding: 0 11px; }
  :global(.rail.expanded) .tool span { display: inline; }
  button:hover, .tool[aria-pressed="true"] { background: var(--surface-active); color: var(--text); }
  .tool[aria-pressed="true"] { color: var(--accent); }
  button:disabled { opacity: .5; cursor: default; }
  label {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: 5px;
    font-size: 13px;
    align-items: center;
  }
  output { color: var(--muted); font-variant-numeric: tabular-nums; }
  input { margin: 0; accent-color: var(--accent); cursor: pointer; }
  input[type="range"] { grid-column: 1 / -1; }
  input[type="checkbox"] { width: 16px; height: 16px; }
  .lock { border-top: 1px solid var(--border); padding-top: 14px; }
  p { margin: -6px 0 0; color: var(--muted); font-size: 12px; line-height: 1.5; overflow-wrap: anywhere; }
  p[role="alert"] { color: var(--accent); }
  .toggle { background: var(--surface); color: var(--text); padding: 10px; border: 1px solid var(--border); }
</style>
