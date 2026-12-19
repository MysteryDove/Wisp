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
