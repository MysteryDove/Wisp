// Node 22.18+ · node --test src/lib/speakers.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { speakerName, speakerLetter, editableSpeaker, speakerExamples, normalizeSpeakerName } from "./speakers.ts";

const system = (speaker, text = "Hi") => ({ source: "System", speaker, text });
const aliases = { 0: "佐藤" };

test("live and reopened notes share labels, independent of arrival order", () => {
  assert.equal(speakerName(system(0), aliases), "佐藤");
  assert.equal(speakerName({ source: "system", speaker: 0 }, aliases), "佐藤");
  assert.equal(speakerName(system(1), aliases), "B");
  assert.equal(speakerName(system(null), aliases, "我", "对方"), "对方");
  assert.equal(speakerName({ source: "file", speaker: null }, aliases), "");
  assert.equal(speakerName({ source: "File", speaker: 0 }, aliases), "佐藤");
  assert.deepEqual([0, 1, 25, 26, 51, 52, 701, 702].map(speakerLetter), ["A", "B", "Z", "AA", "AZ", "BA", "ZZ", "AAA"]);
  assert.equal(speakerLetter(Infinity), "");
});

test("a room mic supports speaker names while a mic with no ID stays local", () => {
  for (const source of ["Microphone", "mic"]) {
    const mic = { source, speaker: null, text: "Me speaking" };
    assert.equal(speakerName(mic, aliases), "Me");
    assert.equal(editableSpeaker(mic), false);
    const room = { source, speaker: 0, text: "Hello everyone" };
    assert.equal(speakerName(room, aliases), "佐藤");
    assert.equal(editableSpeaker(room), true);
    assert.deepEqual(speakerExamples([mic, room]), [[0, "Hello everyone"]]);
    assert.deepEqual(speakerExamples([mic, system(1, "Hi"), system(null), system(0, "你好"), system(0)]),
      [[0, "你好"], [1, "Hi"]]);
  }
});

test("normalization mirrors meeting Markdown export", () => {
  assert.equal(normalizeSpeakerName("   山田\t太郎 \r\n\u202eabc  "), "山田 太郎 abc");
  assert.equal(normalizeSpeakerName("🎤".repeat(65)), "🎤".repeat(64));
  assert.equal(normalizeSpeakerName("  \n "), "");
  assert.equal(speakerName(system(0), { 0: "  " }), "A");
});

test("silent first partials do not prevent editing a voice or finding a later example", () => {
  assert.deepEqual(speakerExamples([system(0, " "), system(1, ""), system(0, "Hi")]), [[0, "Hi"], [1, ""]]);
});
