import type { CloudProvider } from "./cloud.svelte";

export type Profile = { provider: string; id: string; label: string };
export const MODELS_KEY = "wisp.assistProfiles.v1";

// Suggestions only. Never populate the live selector from this list directly.
export type AssistModel = { id: string; label: string; kind: "chat" | "realtime" };
export const ASSIST_CATALOG: Record<string, AssistModel[]> = {
  openrouter: [
    { id: "openai/gpt-5.4-mini", label: "GPT-5.4 mini", kind: "chat" },
    { id: "google/gemini-3.5-flash", label: "Gemini 3.5 Flash", kind: "chat" },
    { id: "qwen/qwen3-32b", label: "Qwen3 32B", kind: "chat" },
  ],
  openai: [
    { id: "gpt-5.5", label: "GPT-5.5", kind: "chat" },
    { id: "gpt-5.4", label: "GPT-5.4", kind: "chat" },
    { id: "gpt-5.4-mini", label: "GPT-5.4 mini", kind: "chat" },
    { id: "gpt-5.4-nano", label: "GPT-5.4 nano", kind: "chat" },
    { id: "gpt-5.1", label: "GPT-5.1", kind: "chat" },
    { id: "gpt-5", label: "GPT-5", kind: "chat" },
    { id: "gpt-5-mini", label: "GPT-5 mini", kind: "chat" },
    { id: "gpt-5-nano", label: "GPT-5 nano", kind: "chat" },
    { id: "gpt-realtime-mini", label: "GPT Realtime mini", kind: "realtime" },
    { id: "gpt-realtime", label: "GPT Realtime", kind: "realtime" },
  ],
  groq: [
    { id: "openai/gpt-oss-120b", label: "GPT-OSS 120B", kind: "chat" },
    { id: "openai/gpt-oss-20b", label: "GPT-OSS 20B", kind: "chat" },
    { id: "llama-3.3-70b-versatile", label: "Llama 3.3 70B", kind: "chat" },
    { id: "llama-3.1-8b-instant", label: "Llama 3.1 8B", kind: "chat" },
    { id: "meta-llama/llama-4-scout-17b-16e-instruct", label: "Llama 4 Scout 17B", kind: "chat" },
    { id: "qwen/qwen3-32b", label: "Qwen3 32B", kind: "chat" },
  ],
  qwen: [
    { id: "qwen-max", label: "Qwen Max", kind: "chat" },
    { id: "qwen-plus", label: "Qwen Plus", kind: "chat" },
  ],
  google: [
    { id: "gemini-3.5-flash", label: "Gemini 3.5 Flash", kind: "chat" },
    { id: "gemini-3.1-flash-lite", label: "Gemini 3.1 Flash-Lite", kind: "chat" },
    { id: "gemini-2.5-pro", label: "Gemini 2.5 Pro", kind: "chat" },
    { id: "gemini-2.5-flash", label: "Gemini 2.5 Flash", kind: "chat" },
  ],
};

// Fixed editorial order for multilingual meetings, independent of the API's
// release-date ordering. Missing entries are never injected into the account.
const priority = {
  stt: ["elevenlabs/scribe-v2", "microsoft/mai-transcribe-2.5", "qwen/qwen-audio-3.1-asr-flash"],
  assist: ASSIST_CATALOG.openrouter.map(m => m.id),
};

export function routerRank(kind: "stt" | "assist", id: string): number {
  return priority[kind].indexOf(id) + 1;
}

export function rankedModels<T extends { id: string }>(kind: "stt" | "assist", rows: T[]): T[] {
  const score = (m: T) => routerRank(kind, m.id) || Number.MAX_SAFE_INTEGER;
  return [...rows].sort((a, b) => score(a) - score(b));
}

export function validId(provider: string, id: string): boolean {
  if (!id || id.length > 200 || /\s|[\p{Cc}]/u.test(id) || /^(sk-|gsk_|https?:)/i.test(id)) return false;
  return provider !== "openrouter" || /^~?[a-z0-9._-]+\/[a-z0-9._:-]+$/i.test(id);
}

export function parseModels(raw: string | null): Profile[] {
  const list: Profile[] = [];
  try {
    const parsed = JSON.parse(raw ?? "[]");
    if (!Array.isArray(parsed)) return [];
    for (const entry of parsed) {
      if (typeof entry?.provider !== "string" || !entry.provider || typeof entry.id !== "string") continue;
      const { provider, id } = entry;
      if (!validId(provider, id) || list.some(m => m.provider === provider && m.id === id)) continue;
      const label = typeof entry.label === "string" ? entry.label.trim().slice(0, 80) : "";
      list.push({ provider, id, label: label || id });
    }
  } catch { return []; }
  return list;
}

export function modelKind(provider: string, id: string): AssistModel["kind"] {
  return provider === "openai" && ASSIST_CATALOG.openai.some(m => m.id === id && m.kind === "realtime")
    ? "realtime" : "chat";
}

export function choices(providers: CloudProvider[], profiles: Profile[], live: boolean) {
  return providers.filter(p => p.keySet || p.assistKeyOptional).map(provider => ({
    provider,
    models: profiles.filter(m => m.provider === provider.id &&
      (provider.custom || !provider.models.some(stt => stt.id === m.id)))
      .map(m => ({ ...m, kind: modelKind(provider.id, m.id) }))
      .filter(m => live || m.kind !== "realtime"),
  })).filter(group => group.models.length).map(group => group.provider.id === "openrouter"
    ? { ...group, models: rankedModels("assist", group.models) }
    : group);
}
