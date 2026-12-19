import assert from "node:assert/strict";
import test from "node:test";
import { searchRouterModels } from "./routerModels.ts";
import { validId } from "./assistModels.ts";

test("search matches providers, IDs and labels without merging the directories", () => {
  const stt = [{ id: "vendor/asr", name: "中文语音" }];
  const chat = [{ id: "~vendor/latest:free", name: "Chat Mini" }];
  assert.deepEqual(searchRouterModels(stt, "中文  VENDOR"), stt);
  assert.deepEqual(searchRouterModels(chat, " ASR "), []);
  assert.deepEqual(searchRouterModels(chat, "mini :FREE"), chat);
  assert.deepEqual(searchRouterModels(chat, " "), chat);
  assert.ok(validId("openrouter", chat[0].id));
});

test("meeting recommendations stay first after filtering, with no missing or unrelated IDs inserted", async () => {
  const { rankedModels, routerRank, choices } = await import("./assistModels.ts");
  const stt = ["other/one", "qwen/qwen-audio-3.1-asr-flash", "other/two", "elevenlabs/scribe-v2"]
    .map(id => ({ id, name: "Speech" }));
  const ranked = rankedModels("stt", stt);
  assert.deepEqual(ranked, [stt[3], stt[1], stt[0], stt[2]]);
  assert.equal(routerRank("stt", ranked[1].id), 3);
  assert.deepEqual(searchRouterModels(ranked, "speech"), ranked);
  const profiles = ["org/custom", "google/gemini-3.5-flash", "openai/gpt-5.4-mini"]
    .map(id => ({ provider: "openrouter", id, label: id }));
  const models = choices([{ id: "openrouter", models: [], keySet: true }], profiles, true)[0].models;
  assert.deepEqual(models.map(m => m.id), profiles.map(m => m.id).reverse());
});
