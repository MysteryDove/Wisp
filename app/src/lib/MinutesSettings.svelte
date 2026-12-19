<script lang="ts">
  import { i18n } from "./i18n.svelte";
  import { openAssistantSettings } from "./cloud.svelte";
  import { minutes, minutesOptions, setMinutesDefault, setMinutesTemplate } from "./minutes.svelte";

  const t = $derived(i18n.t.minutes);
  const options = $derived(minutesOptions());
  const chosen = $derived(options.find(o => o.value === minutes.model));
  let template = $state("");
  let saved = $state(false);
  let error = $state("");

  $effect(() => { template = minutes.template || t.template; });

  function save(value: string) {
    try {
      setMinutesTemplate(value.trim() === t.template ? "" : value.trim());
      template = minutes.template || t.template;
      saved = true;
      error = "";
    } catch (e) { error = String(e); }
  }
</script>

<div class="minutes-settings">
  <p>{t.intro}</p>
  <label>{t.defaultModel}
    <select value={minutes.model} disabled={!options.length}
      onchange={(e) => {
        try { setMinutesDefault(e.currentTarget.value); error = ""; }
        catch (reason) { error = String(reason); }
      }}>
      <option value="">{t.ask}</option>
      {#if minutes.model && !chosen}<option disabled value={minutes.model}>{t.unavailable}</option>{/if}
      {#each options as option (option.value)}
        <option value={option.value}>{option.label}</option>
      {/each}
    </select>
  </label>
  {#if chosen}<small>{chosen.model}</small>
  {:else if !options.length || minutes.model}<p>{t.unavailable}</p>{/if}
  <button class="link" onclick={openAssistantSettings}>{i18n.t.assist.manageInModels} ↗</button>
  <label>{t.base}
    <textarea rows="7" maxlength="6000" bind:value={template} oninput={() => saved = false}></textarea>
  </label>
  <div class="buttons">
    <button onclick={() => save("")}>{t.restore}</button>
    {#if saved}<span role="status">{t.saved}</span>{/if}
    <button class="primary" disabled={!template.trim()} onclick={() => save(template)}>{i18n.t.common.save}</button>
  </div>
  {#if error}<p role="alert">{error}</p>{/if}
</div>

<style>
  .minutes-settings { display:grid; grid-template-columns:minmax(0,1fr); gap:12px; color:var(--text); font-size:13px; }
  p,small,span { color:var(--muted); line-height:1.5; margin:0; overflow-wrap:anywhere; }
  label { display:grid; gap:7px; font-weight:600; }
  textarea,select,button { background:var(--surface); box-sizing:border-box; font:inherit; font-weight:400; color:var(--text); border:1px solid var(--border-strong); border-radius:8px; padding:8px 10px; }
  select,textarea { width:100%; min-width:0; line-height:1.55; }
  textarea { resize:vertical; }
  .buttons { display:flex; align-items:center; gap:12px; }
  button { cursor:pointer; }
  .link { justify-self:start; color:var(--accent); background:none; border:none; padding:0; margin-bottom:4px; }
  .primary { margin-left:auto; background:var(--accent); color:white; border-color:transparent; }
  :disabled { opacity:.55; cursor:default; }
  [role=alert] { color:var(--stop); }
</style>
