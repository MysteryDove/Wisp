<script lang="ts">
  import RouterBrowser from "./RouterBrowser.svelte";
  import { ASSIST_CATALOG, modelKind, validId, type Profile } from "./assistModels";
  import { cloudState, router, openEndpointsModal, saveProfiles, setCloudKey } from "./cloud.svelte";
  import { i18n } from "./i18n.svelte";

  const t = $derived(i18n.t.assistModels);
  const providers = $derived(cloudState.providers.filter(p =>
    p.custom || p.id === "openrouter" || Object.hasOwn(ASSIST_CATALOG, p.id)));
  let providerId = $state("");
  let model = $state("");
  let label = $state("");
  let key = $state("");
  let editing = $state(-1);
  let error = $state("");
  let busy = $state(false);
  let form: HTMLFormElement;
  let modelInput: HTMLInputElement;
  const provider = $derived(providers.find(p => p.id === providerId));
  const presets = $derived(provider?.custom
    ? provider.models.map(m => ({ id: m.id, label: m.name }))
    : providerId === "openrouter" && router.catalog ? [] : ASSIST_CATALOG[providerId] ?? []);
  const id = $derived(model.trim());
  const duplicate = $derived(cloudState.profiles.some((m, i) =>
    i !== editing && m.provider === providerId && m.id === id));
  const stt = $derived(!provider?.custom && (provider?.models.some(m => m.id === id) ||
    (providerId === "openrouter" && router.catalog?.stt.some(m => m.id === id))));
  const invalid = $derived(id && !validId(providerId, id));
  const realtime = $derived(modelKind(providerId, id) === "realtime");
  const problem = $derived(duplicate ? t.duplicate : stt ? t.speechOnly : invalid ? t.invalid : "");

  $effect(() => {
    if (!provider && providers.length) {
      chooseProvider(providers.find(p => p.keySet)?.id ?? providers.find(p => p.id === "openrouter")?.id ?? providers[0].id);
    }
  });

  function chooseProvider(value: string) {
    providerId = value;
    model = providers.find(p => p.id === value && p.custom)?.models[0]?.id ?? "";
    label = key = error = "";
  }

  function edit(m: Profile, index: number) {
    chooseProvider(m.provider);
    model = m.id;
    label = m.label;
    editing = index;
    form.scrollIntoView({ block: "nearest" });
  }

  function reset() {
    editing = -1;
    model = label = key = error = "";
  }

  function remove(index: number) {
    try {
      saveProfiles(cloudState.profiles.filter((_, i) => i !== index));
      reset();
    } catch (e) { error = String(e); }
  }

  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !provider || !id || problem || (!provider.keySet && !provider.assistKeyOptional && !key.trim())) return;
    busy = true;
    const name = label.trim() || (provider.id === "openrouter" && router.catalog?.assist.find(m => m.id === id)?.name) || presets.find(m => m.id === id)?.label || id;
    const entry = { provider: provider.id, id, label: name };
    const next = [...cloudState.profiles];
    if (editing >= 0) next[editing] = entry;
    else next.push(entry);
    try {
      if (!provider.keySet && key.trim()) await setCloudKey(provider.id, key);
      saveProfiles(next);
      reset();
    } catch (e) { error = String(e); }
    finally { busy = false; }
  }
</script>

<div class="assist-profiles">
  <p>{t.intro}</p>
  <form bind:this={form} onsubmit={save}>
    <fieldset disabled={busy}>
      <label>{t.provider}
        <select value={providerId} onchange={(e) => chooseProvider(e.currentTarget.value)}>
          {#each providers as p (p.id)}<option value={p.id}>{p.name}</option>{/each}
        </select>
      </label>
      {#if provider?.id === "openrouter"}
        <RouterBrowser {provider} pick={(row) => { model = row.id; modelInput.focus(); }} />
      {:else if provider && !provider.keySet && !provider.assistKeyOptional}
        <label>API key
          <input type="password" autocomplete="off" spellcheck="false" bind:value={key}
            placeholder={i18n.t.endpoints.keyPlaceholder} />
        </label>
      {:else if provider?.keySet}
        <div class="key">{i18n.t.endpoints.keySet} · {provider.keyHint}
        </div>
      {/if}
      <label>{t.model}
        <input bind:this={modelInput} list="assist-presets" autocomplete="off" spellcheck="false" required maxlength="200"
          placeholder={providerId === "openrouter" ? ASSIST_CATALOG.openrouter[0].id : t.enterId} bind:value={model} />
      </label>
      <datalist id="assist-presets">
        {#each presets as item (item.id)}<option value={item.id}>{item.label}</option>{/each}
      </datalist>
      {#if presets.length}
        <div class="presets">
          {#each presets.slice(0,3) as item (item.id)}
            <button type="button" onclick={() => model = item.id}>{item.label}</button>
          {/each}
        </div>
      {/if}
      <label>{t.label}
        <input bind:value={label} maxlength="80" autocomplete="off" placeholder={t.optional} />
      </label>
      <p class:warning={realtime}>{realtime ? t.audio : t.text}</p>
      {#if problem || error}<p class="warning" role="alert">{problem || error}</p>{/if}
      <div class="buttons">
        <button class="link" type="button" onclick={openEndpointsModal}>{t.credentials}</button>
        {#if editing >= 0}<button type="button" onclick={reset}>{i18n.t.common.cancel}</button>{/if}
        <button class="primary" type="submit" disabled={!provider || !id || !!problem || (!provider.keySet && !provider.assistKeyOptional && !key.trim())}>
          {editing < 0 ? t.add : i18n.t.common.save}
        </button>
      </div>
    </fieldset>
  </form>

  <h3>{t.configured} · {cloudState.profiles.length}</h3>
  {#if !cloudState.profiles.length}<p>{t.empty}</p>{/if}
  {#each cloudState.profiles as m, i (m.provider + "/" + m.id)}
    {@const p = providers.find(p => p.id === m.provider)}
    <div class="row" class:active={editing === i}>
      <div class="details">
        <strong>{m.label}</strong>
        <span>{p?.name ?? m.provider} · {m.id}</span>
        {#if !p?.keySet && !p?.assistKeyOptional}<span class="warning">{i18n.t.assist.apiKeyNeeded}</span>{/if}
      </div>
      <small>{modelKind(m.provider, m.id) === "chat" ? "Chat" : "Realtime"}</small>
      <button disabled={busy} onclick={() => edit(m, i)}>{i18n.t.common.edit}</button>
      <button disabled={busy} onclick={() => remove(i)}>{i18n.t.common.remove}</button>
    </div>
  {/each}
</div>

<style>
  .assist-profiles { font-size: 13px; color: var(--text); }
  p { color: var(--muted); line-height: 1.5; margin: 0; }
  form { margin: 14px 0 19px; }
  fieldset { min-width: 0; display: grid; gap: 11px; margin: 0; padding: 14px;
    background: var(--surface); border: 1px solid var(--border); border-radius: 12px; }
  label { display: grid; gap: 5px; font-size: 12px; font-weight: 550; }
  input,select,button { font: inherit; color: var(--text); background: var(--bg);
    border: 1px solid var(--border-strong); border-radius: 7px; padding: 7px 9px; }
  input, select { min-width: 0; width: 100%; box-sizing: border-box; font-weight: 400; font-size: 13px; }
  input:focus,select:focus { outline: 1px solid var(--accent); }
  button { cursor: pointer; padding: 5px 9px; font-size: 12px; }
  button:hover:enabled { border-color: var(--accent); }
  button:disabled { cursor: default; opacity: .5; }
  .buttons,.row,.presets { display: flex; gap: 7px; align-items: center; flex-wrap: wrap; }
  .presets button { font-size: 11px; border-radius: 24px; padding: 3px 9px; overflow-wrap: anywhere; }
  .link { padding-left: 0; margin-right: auto; border: none; background: none; color: var(--accent); }
  .primary { background: var(--accent); color: white; border-color: transparent; font-weight: 600; }
  .key,small,span { color: var(--muted); font-size: 12px; }
  .warning { color: var(--accent); }
  h3 { margin: 0 0 8px; font-size: 13px; }
  .row { padding: 10px 0; border-top: 1px solid var(--border); }
  .row.active strong { color: var(--accent); }
  .details { flex: 1; min-width: 110px; overflow-wrap: anywhere; display: grid; gap: 3px; }
</style>
