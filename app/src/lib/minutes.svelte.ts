// Meeting minutes have an independent default. Neither a live selection nor a
// one-off override here should silently switch the other surface's provider.
import { SvelteMap, SvelteSet } from "svelte/reactivity";
import { choices } from "./assistModels";
import { cloudState } from "./cloud.svelte";
import { i18n } from "./i18n.svelte";

const MODEL = "wisp.minutesModel.v1";
const TEMPLATE = "wisp.minutesTemplate.v1";

export const minutes = $state({
  model: localStorage.getItem(MODEL) ?? "",
  template: localStorage.getItem(TEMPLATE) ?? "",
});

// Shared by the stopped recording and Library, even when switching views mid-job.
export const generating = new SvelteSet<string>();

export const minutesErrors = new SvelteMap<string, string>();

export function minutesOptions() {
  return choices(cloudState.providers, cloudState.profiles, false).flatMap(({ provider, models }) =>
    models.map(m => ({
      value: JSON.stringify([provider.id, m.id]),
      provider: provider.id, model: m.id,
      label: provider.name + " · " + m.label,
      endpoint: provider.custom ? provider.baseUrl : provider.name,
    })));
}

export function setMinutesDefault(value: string) {
  localStorage.setItem(MODEL, value);
  minutes.model = value;
}

export function setMinutesTemplate(template: string) {
  localStorage.setItem(TEMPLATE, template);
  minutes.template = template;
}

export function minutesPrompt() {
  return minutes.template.trim() || i18n.t.minutes.template;
}
