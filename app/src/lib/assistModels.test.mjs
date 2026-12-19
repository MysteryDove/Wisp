import assert from "node:assert/strict";
import test from "node:test";
import { choices, parseModels, modelKind, validId } from "./assistModels.ts";

const p = (id, keySet = true, custom = false) => ({ id, keySet, custom, models: [], baseUrl: "https://example.org/v1" });
const providers = [p("openrouter"), p("openai"), p("custom-1", true, true)];
const profiles = [
  { provider: "openai", id: "gpt-realtime-mini", label: "Audio" },
  { provider: "openrouter", id: "org/example", label: "My notes" },
];

test("only explicit, ready choices appear, scoped to provider and mode", () => {
  assert.deepEqual(choices(providers, [], true), []);
  const live = choices(providers, profiles, true);
  assert.deepEqual(live.map(g => g.provider.id), ["openrouter", "openai"]);
  assert.equal(live[0].models[0].label, "My notes");
  assert.equal(live[1].models[0].kind, "realtime");
  assert.equal(modelKind("custom-1", "gpt-realtime-mini"), "chat");
  assert.equal(choices(providers, profiles, false).length, 1);
  assert.deepEqual(choices([p("openrouter", false)], profiles, true), []);
});

test("invalid and duplicate profiles are ignored, extra fields never round trip", () => {
  assert.deepEqual(parseModels("invalid json"), []);
  assert.deepEqual(parseModels(JSON.stringify([null, {}, {...profiles[0], key:"ignore"}, ...profiles])), profiles);
  assert.equal(validId("openrouter", "missing-slug"), false);
  assert.equal(validId("openrouter", "vendor/model:free"), true);
  assert.equal(validId("custom-1", "qwen3:8b"), true);
  assert.equal(validId("openai", "sk-test-credentials"), false);
});

test("local assistants can run without credentials, STT entries stay out of the picker", () => {
  const local = { ...p("custom-1", false, true), assistKeyOptional: true };
  const ollama = { provider: "custom-1", id: "qwen3:8b", label: "Local" };
  assert.equal(choices([local], [ollama], true)[0].models[0].id, ollama.id);
  const router = { ...p("openrouter"), models: [{ id: "org/example" }] };
  assert.deepEqual(choices([router], profiles, true), []);
});
