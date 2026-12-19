<script lang="ts">
  import { tick } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { i18n } from "$lib/i18n.svelte";
  import {
    editableSpeaker,
    normalizeSpeakerName,
    speakerExamples,
    speakerLetter,
    type SpeakerAliases,
    type SpeakerSegment,
  } from "$lib/speakers";

  let {
    meetingId,
    segments,
    aliases = $bindable({}),
    onaliases,
  }: {
    /** Empty when autosave is disabled. Edits then apply to this view / manual export only. */
    meetingId: string;
    segments: SpeakerSegment[];
    aliases?: SpeakerAliases;
    onaliases?: (id: string, updated: SpeakerAliases) => void;
  } = $props();

  let dialog: HTMLDialogElement;
  let draft = $state<SpeakerAliases>({});
  let examples = $state<[number, string][]>([]);
  let saving = $state(false);
  let error = $state("");
  let editingId = $state<string | null>(null);

  $effect(() => {
    if (editingId !== null && meetingId !== editingId) dialog.close();
  });

  export async function edit(id?: number) {
    if (saving) return;
    examples = speakerExamples(segments);
    if (!examples.length) return;
    editingId = meetingId;
    draft = { ...aliases };
    error = "";
    await tick();
    dialog.showModal();
    const input = dialog.querySelector<HTMLInputElement>(id == null ? "input" : `input[data-voice="${id}"]`);
    input?.focus();
    input?.select();
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    const id = editingId;
    if (saving || id === null || id !== meetingId) return;
    const next = { ...aliases };
    for (const [speaker] of examples) {
      const name = normalizeSpeakerName(draft[speaker] ?? "");
      if (name) next[speaker] = name;
      else delete next[speaker];
    }
    saving = true;
    error = "";
    try {
      if (id) await invoke("set_speaker_aliases", { meetingId: id, aliases: next });
      if (id !== meetingId) return;
      aliases = next;
      onaliases?.(id, next);
      dialog.close();
    } catch (e) {
      error = String(e);
    } finally {
      saving = false;
    }
  }
</script>

{#if segments.some(editableSpeaker)}
  <button class="trigger" type="button" onclick={() => edit()} aria-haspopup="dialog">
    <svg width="14" height="14" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5"
      stroke-linejoin="round" stroke-linecap="round" aria-hidden="true">
      <circle cx="7" cy="6" r="3.2" />
      <path d="M1 17a6 6 0 0 1 9-5m2-9a3 3 0 0 1 0 6m0 6 5-5 2 2-5 5-3 1z" />
    </svg>
    {i18n.t.library.speakerNames}
  </button>
{/if}

<dialog
  bind:this={dialog}
  aria-label={i18n.t.library.speakerNames}
  oncancel={(event) => { if (saving) event.preventDefault(); }}
  onclose={() => { editingId = null; examples = []; draft = {}; }}
>
  <form onsubmit={save}>
    <header>
      <h2>{i18n.t.library.speakerNames}</h2>
      <p>{meetingId ? i18n.t.library.speakerHint : i18n.t.library.speakerTemporary}</p>
    </header>
    <div class="voices">
      {#each examples as [speaker, snippet] (speaker)}
        {@const letter = speakerLetter(speaker)}
        <label>
          <span class="letter">{letter}</span>
          <input
            aria-label={i18n.t.library.speakerNameFor(letter)}
            data-voice={speaker}
            bind:value={draft[speaker]}
            maxlength="64"
            placeholder={letter}
            autocomplete="off"
            disabled={saving}
          />
          <span title={snippet} class="example">{snippet}</span>
        </label>
      {/each}
    </div>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
    <footer>
      <button type="button" disabled={saving} onclick={() => dialog.close()}>{i18n.t.common.cancel}</button>
      <button type="submit" class="primary" disabled={saving}>{i18n.t.common.save}</button>
    </footer>
  </form>
</dialog>

<style>
  button {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border: 1px solid var(--border-strong);
    border-radius: 8px;
    background: var(--surface);
    color: var(--text);
    padding: 7px 13px;
    font: inherit;
    font-size: 13px;
    cursor: pointer;
  }
  .trigger {
    padding: 5px 10px;
    font-size: 12px;
    color: var(--muted);
    white-space: nowrap;
  }
  button:hover {
    color: var(--text);
    background: var(--surface-active);
  }
  button.primary {
    background: var(--accent);
    color: white;
    border-color: transparent;
    font-weight: 500;
  }
  button.primary:hover { background: var(--accent-hover); }
  button:disabled { opacity: .6; cursor: wait; }
  dialog {
    width: min(400px, 90vw);
    padding: 0;
    color: var(--text);
    background: var(--bg);
    border: 1px solid var(--border-strong);
    border-radius: 16px;
    box-shadow: 0 20px 60px rgb(0 0 0 / .2);
    font-family: var(--font-sans);
    text-align: left;
    text-transform: none;
    letter-spacing: normal;
    font-weight: 400;
    white-space: normal;
  }
  dialog::backdrop { background: rgb(0 0 0 / .36); }
  form { display: flex; flex-direction: column; max-height: 84vh; margin: 0; }
  header { padding: 18px 20px 12px; }
  h2 { margin: 0 0 5px; font-size: 16px; font-weight: 600; }
  p { color: var(--muted); font-size: 13px; line-height: 1.5; margin: 0; }
  .error { color: var(--stop); padding: 0 20px 10px; overflow-wrap: anywhere; }
  .voices { padding: 0 20px 16px; overflow-y: auto; }
  label {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    align-items: center;
    gap: 5px 12px;
    padding: 8px 0;
  }
  .letter {
    display: grid;
    place-items: center;
    min-width: 29px;
    height: 29px;
    border-radius: 50%;
    color: var(--accent);
    background: color-mix(in srgb, var(--accent) 11%, transparent);
    font: 600 13px var(--font-mono);
  }
  input {
    padding: 8px 10px;
    font: 14px var(--font-sans);
    min-width: 0;
    color: var(--text);
    background: var(--surface);
    border: 1px solid var(--border-strong);
    border-radius: 8px;
  }
  input:focus { outline: 2px solid var(--accent); outline-offset: -1px; }
  .example {
    grid-column: 2;
    color: var(--muted);
    font-size: 12px;
    line-height: 1.45;
    text-overflow: ellipsis;
    white-space: nowrap;
    overflow: hidden;
  }
  footer { display: flex; justify-content: end; gap: 8px; padding: 14px 20px; border-top: 1px solid var(--border); }
</style>
