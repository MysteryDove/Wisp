<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { openPath } from "@tauri-apps/plugin-opener";
  import { i18n } from "./i18n.svelte";
  import { cloudState, openAssistantSettings } from "./cloud.svelte";
  import { generating, minutesErrors, minutes, minutesOptions, minutesPrompt } from "./minutes.svelte";
  import type { SpeakerAliases } from "./speakers";

  let { meetingId, aliases, onwritten }: {
    meetingId: string; aliases: SpeakerAliases; onwritten?: (id: string) => void;
  } = $props();
  type Document = { path: string; body: string; model: string; stale: boolean; revision: string };
  const t = $derived(i18n.t.minutes);
  const busy = $derived(generating.has(meetingId));
  const models = $derived(minutesOptions());
  let dialog: HTMLDialogElement;
  let doc = $state<Document | null>(null);
  let choice = $state("");
  const selected = $derived(models.find(o => o.value === choice));
  let prompt = $state("");
  let extra = $state("");
  let openError = $state("");
  let readError = $state("");
  const error = $derived(readError || openError || minutesErrors.get(meetingId));
  let loading = $state(true);
  let sequence = 0;

  function message(e: unknown) {
    switch (String(e)) {
      case "minutes-changed": return t.changed;
      case "minutes-conflict": return t.conflict;
      case "minutes-empty": return t.empty;
      case "minutes-busy": return t.working;
      case "minutes-model": return t.unavailable;
      case "minutes-context": return t.context;
      case "minutes-unfinished": return t.unfinished;
      default: return String(e);
    }
  }

  async function refresh(id: string) {
    const token = ++sequence;
    loading = true;
    readError = "";
    try {
      const next = await invoke<Document | null>("meeting_minutes", { meetingId: id });
      if (sequence === token && meetingId === id) doc = next;
    } catch (e) {
      if (sequence === token && meetingId === id) readError = message(e);
    } finally {
      if (sequence === token) loading = false;
    }
  }

  // Reload the saved version after a rename or a job completing in another view.
  // This is read-only. Only generate() may issue a model request.
  $effect(() => {
    void aliases;
    if (!busy) void refresh(meetingId);
    return () => { sequence++; };
  });

  function show() {
    if (!busy || !prompt) {
      choice = minutes.model;
      prompt = minutesPrompt();
      openError = "";
      if (!busy) void refresh(meetingId);
    }
    dialog.showModal();
  }

  function settings() {
    dialog.close();
    if (!models.length) openAssistantSettings();
    else {
      cloudState.settingsTarget = "minutes";
      cloudState.endpointsOpen = true;
    }
  }

  async function generate() {
    if (!selected || busy || loading || readError || !prompt.trim()) return;
    const id = meetingId;
    const request = { meetingId: id, provider: selected.provider, model: selected.model,
      prompt: prompt.trim(), extra: extra.trim(), previous: doc?.revision ?? null };
    generating.add(id);
    openError = "";
    minutesErrors.delete(id);
    try {
      const result = await invoke<Document>("generate_minutes", { request });
      if (meetingId === id) doc = result;
      extra = "";
      onwritten?.(id);
    } catch (e) {
      minutesErrors.set(id, message(e));
    } finally {
      generating.delete(id);
    }
  }
</script>

<button class="minutes-trigger" class:stale={doc?.stale} onclick={show} aria-haspopup="dialog">
  {busy ? t.working : doc?.stale ? t.outdated : doc ? t.title : t.generate}
</button>

<dialog bind:this={dialog} aria-label={t.title}>
  <header>
    <h2>{t.title}</h2>
    <button class="close" aria-label={i18n.t.common.close} onclick={() => dialog.close()}>×</button>
  </header>
  <div class="content">
    {#if doc}
      <section>
        <div class="row">
          <strong>{doc.model}</strong>
          <button class="link" title={doc.path}
            onclick={() => openPath(doc!.path).catch(e => openError = String(e))}>{t.open} ↗</button>
        </div>
        {#if doc.stale}<p class="warning">{t.stale}</p>{/if}
        <textarea class="preview" readonly rows="9" aria-label={t.title} value={doc.body}></textarea>
      </section>
    {/if}
    {#if !busy}
      <div class="row">
        <label for="minutes-model">{t.model}</label>
        <button class="link" onclick={settings}>{models.length ? t.settings : i18n.t.assist.manageInModels} ↗</button>
      </div>
      <select id="minutes-model" bind:value={choice} disabled={!models.length}>
        <option value="">{t.select}</option>
        {#if choice && !selected}<option disabled value={choice}>{t.unavailable}</option>{/if}
        {#each models as model (model.value)}
          <option value={model.value}>{model.label}</option>
        {/each}
      </select>
      {#if !models.length || (choice && !selected)}<p>{t.unavailable}</p>{/if}
      {#if selected}<small>{selected.endpoint} · {selected.model}</small>{/if}
      <details>
        <summary>{t.base}</summary>
        <textarea rows="5" maxlength="6000" aria-label={t.base} bind:value={prompt}></textarea>
      </details>
      <label for="minutes-extra">{t.extra}</label>
      <textarea id="minutes-extra" rows="3" maxlength="4000" bind:value={extra} placeholder={t.example}></textarea>
      <p>{t.disclosure} {doc ? t.replace : t.location}</p>
    {:else}
      <p role="status">{t.progress}</p>
    {/if}
    {#if error}<p role="alert">{error}</p>{/if}
  </div>
  <footer>
    <button onclick={() => dialog.close()}>{i18n.t.common.close}</button>
    <button class="primary" disabled={!selected || !prompt.trim() || busy || loading || !!readError} onclick={generate}>
      {busy ? t.working : doc ? t.regenerate : t.generate}
    </button>
  </footer>
</dialog>

<style>
  button,select,textarea { font:inherit; color:var(--text); background:var(--surface); border:1px solid var(--border-strong); border-radius:8px; padding:7px 10px; }
  button { cursor:pointer; font-size:13px; }
  button:hover:enabled { border-color:var(--accent); }
  .minutes-trigger { color:var(--accent); font-size:12px; font-weight:600; padding:5px 9px; }
  .stale,.warning,[role=alert] { color:var(--stop); }
  dialog { box-sizing:border-box; padding:0; width:min(540px,94vw); max-height:90vh; background:var(--bg); color:var(--text); border:1px solid var(--border); border-radius:16px; box-shadow:0 20px 60px #0003; font-size:13px; }
  dialog[open] { display:flex; flex-direction:column; }
  dialog::backdrop { background:#0005; }
  header,.row,footer { display:flex; align-items:center; gap:12px; justify-content:space-between; }
  header,footer { padding:13px 18px; flex:none; }
  header { border-bottom:1px solid var(--border); }
  h2 { margin:0; font-size:16px; }
  .close,.link { padding:1px 3px; color:var(--accent); background:none; border:none; flex:none; }
  .close { color:var(--muted); font-size:22px; line-height:1; }
  .content { padding:16px 18px; display:flex; flex-direction:column; gap:9px; overflow:auto; }
  label,summary { font-weight:550; }
  summary { color:var(--muted); cursor:pointer; margin:4px 0; }
  textarea,select { width:100%; box-sizing:border-box; flex:none; }
  textarea { line-height:1.55; resize:vertical; }
  small,p { color:var(--muted); line-height:1.55; margin:0; overflow-wrap:anywhere; }
  strong { overflow-wrap:anywhere; }
  section { display:grid; gap:8px; padding-bottom:13px; border-bottom:1px solid var(--border); margin-bottom:4px; }
  .preview { white-space:pre-wrap; line-height:1.65; overflow:auto; max-height:26vh; overflow-wrap:anywhere; user-select:text; }
  footer { justify-content:flex-end; border-top:1px solid var(--border); }
  .primary { color:white; background:var(--accent); border-color:transparent; font-weight:600; }
  :disabled { opacity:.5; cursor:default; }
</style>
