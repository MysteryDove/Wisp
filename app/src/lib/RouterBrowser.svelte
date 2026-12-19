<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { addCloudCustomModel, cloudState, router, saveProfiles, setCloudKey, type CloudProvider } from "./cloud.svelte";
  import { validId, rankedModels, routerRank } from "./assistModels";
  import { searchRouterModels, type RouterCatalog, type RouterKind, type RouterModel } from "./routerModels";
  import { i18n } from "./i18n.svelte";

  let { provider, pick }: { provider: CloudProvider; pick?: (row: RouterModel) => void } = $props();
  const t = $derived(i18n.t.router);
  let draft = $state("");
  let editing = $state(false);
  let testing = $state(false);
  let failure = $state("");
  let actionError = $state("");
  let adding = $state(false);
  let result = $state<{ id: string; text: string; error: boolean } | null>(null);
  let tab = $state<RouterKind>("stt");
  const kind = $derived(pick ? "assist" : tab);
  let query = $state({ stt: "", assist: "" });
  let limit = $state(20);
  let list = $state<HTMLDivElement>();
  let ticket = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const entering = $derived(editing || !provider.keySet);
  const sorted = $derived(rankedModels(kind, router.catalog?.[kind] ?? []));
  const rows = $derived(searchRouterModels(sorted, query[kind]));
  const saved = $derived(new Set(kind === "stt" ? provider.models.map(m => m.id)
    : cloudState.profiles.filter(m => m.provider === "openrouter").map(m => m.id)));

  function invalidate() {
    clearTimeout(timer);
    ticket++;
    result = null;
    testing = false;
    failure = "";
  }

  function changeDraft(value: string, pasted: boolean) {
    invalidate();
    draft = value;
    // Auto-connect only on a complete typed key or an OpenRouter paste.
    if (!provider.keySet && (/^sk-or-v1-[0-9a-f]{64}$/i.test(value.trim()) ||
      (pasted && /^sk-or-\S{16,}$/.test(value.trim())))) {
      timer = setTimeout(connect, 450);
    }
  }

  function reset() {
    invalidate();
    draft = "";
    editing = false;
    query = { stt: "", assist: "" };
    actionError = "";
    limit = 20;
  }

  function errorText(e: unknown) {
    switch (String(e)) {
      case "auth": return t.auth;
      case "vault": return t.vaultError;
      case "rate": return t.rate;
      case "format": return t.format;
      case "network": return t.network;
      case "credits": return t.credits;
      case "model": return t.unavailable;
      case "empty": case "response": return t.noResponse;
      default: return t.service;
    }
  }

  async function probe(id: string) {
    if (router.probing || testing || entering || router.saving || !validId("openrouter", id)) return;
    const token = ticket;
    const mode = kind;
    router.probing = true;
    result = { id, text: t.running, error: false };
    const start = performance.now();
    try {
      const reply = await invoke<string>("test_openrouter_model", { model: id, kind });
      if (ticket === token && mode === kind) {
        const ms = Math.round(performance.now() - start);
        result = { id, text: `${ms} ms · ${reply}`, error: false };
      }
    } catch (e) {
      if (ticket === token && mode === kind) result = { id, text: errorText(e), error: true };
    } finally {
      router.probing = false;
    }
  }

  async function connect() {
    if (router.saving || router.probing || testing || (entering && !draft.trim())) return;
    clearTimeout(timer);
    result = null;
    const token = ++ticket;
    const key = entering ? draft.trim() : null;
    const start = performance.now();
    failure = "";
    testing = true;
    try {
      const result = await invoke<RouterCatalog>("openrouter_models", { key });
      if (ticket !== token) return;
      const elapsed = Math.round(performance.now() - start);
      if (key) {
        router.saving = true;
        try { await setCloudKey("openrouter", key); }
        finally { router.saving = false; }
        reset();
      }
      router.latency = elapsed;
      router.catalog = result;
    } catch (e) {
      if (token !== ticket) return;
      const code = String(e);
      failure = errorText(e);
      if (!key && code === "auth") router.catalog = null;
    } finally {
      if (token === ticket) testing = false;
    }
  }

  async function removeKey() {
    reset();
    router.saving = true;
    try { await setCloudKey("openrouter", ""); }
    catch (e) { failure = errorText(e); }
    finally { router.saving = false; }
  }

  function show(next: RouterKind, value: string) {
    if (tab !== next) result = null;
    tab = next;
    query[next] = value;
    limit = 20;
    actionError = "";
    if (list) list.scrollTop = 0;
  }

  async function add(row: RouterModel) {
    if (adding) return;
    actionError = "";
    if (pick) {
      pick(row);
      return;
    }
    adding = true;
    try {
      if (kind === "stt") await addCloudCustomModel("openrouter", row.id, row.name);
      else saveProfiles([...cloudState.profiles, { provider: "openrouter", id: row.id, label: row.name }]);
    } catch (e) { actionError = String(e); }
    finally { adding = false; }
  }

  onMount(() => {
    if (provider.keySet && !router.catalog) void connect();
    return invalidate;
  });
</script>

<div class="directory">
  <div class="bar">
    <strong>OpenRouter</strong>
    {#if !entering}
      <span class="hint">{provider.keyHint}</span>
      <button type="button" disabled={router.saving || router.probing} onclick={() => { invalidate(); editing = true; }}>{i18n.t.common.edit}</button>
      <button type="button" disabled={router.saving || router.probing} onclick={removeKey}>{i18n.t.common.remove}</button>
    {:else if editing}
      <button type="button" disabled={router.saving || router.probing} onclick={reset}>{i18n.t.common.cancel}</button>
    {:else if provider.vaultError}
      <button type="button" disabled={router.saving} onclick={removeKey}>{i18n.t.common.remove}</button>
    {:else}
      <button type="button" onclick={() => openUrl(provider.keysUrl)}>{i18n.t.endpoints.getKey}</button>
    {/if}
  </div>
  <div class="bar">
    {#if entering}
      <input type="password" aria-label="OpenRouter API key" autocomplete="off" spellcheck="false"
        placeholder={i18n.t.endpoints.keyPlaceholder} value={draft} disabled={router.saving || router.probing}
        oninput={(e) => changeDraft(e.currentTarget.value, e instanceof InputEvent && e.inputType === "insertFromPaste")}
        onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); void connect(); } }} />
    {:else if router.catalog && !failure && !testing}
      <span class="status" role="status">{t.connected} · {router.latency} ms</span>
    {/if}
    <button class="test" type="button" disabled={testing || router.saving || router.probing || (entering && !draft.trim())}
      onclick={connect}>{testing ? t.testing : editing ? t.replace : t.test}</button>
  </div>
  <div class="hint">{provider.windowsVault ? t.windows : i18n.t.assistModels.session} · {entering ? t.auto : t.note}</div>
  {#if provider.vaultError && !failure}<div role="alert">{t.vaultError}</div>{/if}
  {#if failure}<div role="alert">{failure}{!entering && router.catalog ? " " + t.stale : ""}</div>{/if}
  {#if router.catalog && !entering}
    {#if !pick}
      <div class="tabs">
        <button type="button" aria-pressed={kind === "stt"} onclick={() => show("stt", query.stt)}>{t.stt} · {router.catalog.stt.length}</button>
        <button type="button" aria-pressed={kind === "assist"} onclick={() => show("assist", query.assist)}>{t.assist} · {router.catalog.assist.length}</button>
      </div>
    {/if}
    <input type="search" onkeydown={(e) => { if (e.key === "Enter") e.preventDefault(); }} autocomplete="off" spellcheck="false" aria-label={kind === "stt" ? t.searchStt : t.searchAssist}
      placeholder={kind === "stt" ? t.searchStt : t.searchAssist} value={query[kind]}
      oninput={(e) => show(kind, e.currentTarget.value)} />
    <div class="hint">{kind === "stt" ? t.sttTest : t.chatTest}</div>
    {#if result}
      <div class="reply" class:failed={result.error} role="status">
        <strong>{result.id}</strong> · {result.text}
      </div>
    {/if}
    <div class="list" bind:this={list}>
      {#each rows.slice(0,limit) as row (row.id)}
        {@const rank = routerRank(kind, row.id)}
        <div class="model-row" class:chosen={result?.id === row.id}>
          <button class="item" type="button" disabled={adding || (!pick && saved.has(row.id)) || !validId("openrouter", row.id)}
            onclick={() => add(row)}>
            <span>{#if rank}<b title={i18n.t.picker.recommended}>★ {rank}</b> {/if}{row.name}<small>{row.id}</small></span>
            <span>{pick ? t.pick : saved.has(row.id) ? t.added : "+ " + i18n.t.common.add}</span>
          </button>
          <button type="button" class="probe" aria-label={t.probe + " " + row.id}
            disabled={router.probing || router.saving || testing || !validId("openrouter", row.id)}
            onclick={() => probe(row.id)}>{router.probing && result?.id === row.id ? "…" : t.probe}</button>
        </div>
      {:else}
        <div class="hint">{t.empty}</div>
      {/each}
      {#if rows.length > limit}<button class="more" type="button" onclick={() => limit += 30}>{t.more} · {rows.length - limit}</button>{/if}
    </div>
    {#if actionError}<div role="alert">{actionError}</div>{/if}
  {/if}
</div>

<style>
  .directory { display:grid; grid-template-columns:minmax(0,1fr); gap:8px; font-size:13px; color:var(--text); width:100%; }
  .bar,.tabs,.item { display:flex; gap:7px; align-items:center; }
  strong,.status { margin-right:auto; }
  .hint,small { font-size:11.5px; color:var(--muted); line-height:1.45; }
  .status { font-size:12px; }
  [role=alert] { color:var(--stop); font-size:12px; }
  input,button { box-sizing:border-box; font:inherit; color:inherit; background:var(--bg); border:1px solid var(--border-strong); border-radius:7px; }
  input { padding:7px 9px; width:100%; min-width:0; }
  button { padding:5px 8px; font-size:12px; cursor:pointer; flex-shrink:0; }
  button:disabled { opacity:.6; cursor:default; }
  .test,button:hover:enabled,button[aria-pressed=true],.item>span+span { color:var(--accent); }
  button:hover:enabled,button[aria-pressed=true] { border-color:var(--accent); }
  .tabs { margin-top:3px; }
  .tabs button { flex:1; font-weight:550; }
  .list { max-height:150px; overflow:auto; overscroll-behavior:contain; }
  .model-row { display:flex; align-items:center; gap:6px; border-bottom:1px solid var(--border); }
  .model-row.chosen { background:var(--surface); }
  .model-row b { margin-right:6px; color:var(--accent); font-size:11px; }
  .probe { font-size:11px; padding:4px 7px; }
  .reply { overflow-wrap:anywhere; font-size:12px; padding:6px 8px; border-left:2px solid var(--accent); background:var(--surface); }
  .failed { color:var(--stop); }
  .item:disabled { opacity:1; }
  .item:disabled>span+span { color:var(--muted); }
  .item { min-width:0; flex:1; text-align:left; justify-content:space-between; padding:7px 5px; border:0; border-radius:0; width:100%; background:none; }
  .item span:first-child { min-width:0; overflow-wrap:anywhere; }
  .item span+span { flex-shrink:0; }
  small { display:block; }
  .more { width:100%; margin-top:5px; }
</style>
