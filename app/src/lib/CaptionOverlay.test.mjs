// Node 22.18+ · node --test src/lib/CaptionOverlay.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { captionRows, captionSettings, placement } from "./CaptionOverlay.ts";

const sample = (id, overrides = {}) => ({
  id,
  source: "System",
  isFinal: true,
  text: `Line ${id}`,
  speaker: id,
  ...overrides,
});

test("only the visible tail crosses windows, and the same ID on both inputs stays distinct", () => {
  const input = [
    sample(1), sample(2), sample(3),
    sample(3, { source: "Microphone", text: "  改めて  " }),
    sample(4, { text: "   " }),
    sample(5, { text: "草稿", isFinal: false, speaker: null }),
  ];
  const rows = captionRows(input, 3, (s) => s.source);
  assert.deepEqual(rows.map((r) => r.text), ["Line 3", "改めて", "草稿"]);
  assert.equal(new Set(rows.map((r) => r.key)).size, 3);
  assert.deepEqual(rows.map((r) => r.draft), [false, false, true]);
  assert.equal(captionRows(input, 2, (s) => s.source).length, 2);
  assert.deepEqual(captionRows([], 3, () => ""), []);
});

test("in-place draft replacement and speaker corrections propagate without duplicates", () => {
  const input = [sample(2, { isFinal: false, text: "I" })];
  const [draft] = captionRows(input, 3, () => "C");
  input[0] = sample(2, { text: "I agree" });
  const [final] = captionRows(input, 3, () => "Yui");
  assert.equal(final.key, draft.key);
  assert.equal(final.draft, false);
  assert.equal(final.label, "Yui");
  assert.equal(final.text, "I agree");
});

test("restored appearance is bounded, without restoring click-through or caption text", () => {
  const defaults = { size: 24, opacity: 88, lines: 3 };
  assert.deepEqual(captionSettings("bad JSON"), defaults);
  assert.deepEqual(captionSettings(null), defaults);
  assert.deepEqual(captionSettings('{"size":99,"opacity":-1,"lines":-3,"locked":true,"text":"private"}'), defaults);
  assert.deepEqual(captionSettings('{"size":28,"opacity":70,"lines":2}'), { size: 28, opacity: 70, lines: 2 });
});

test("anchors to current work area above the taskbar, including negative monitor offsets", () => {
  const area = { position: {x:-1920, y:0}, size: {width:1920, height:1020} };
  const {width,height,x,y} = placement(area, 1.5);
  assert.equal(x + width / 2, -640);
  assert.ok(y > 0 && (y + height) * 1.5 < 1020);
  const narrow = placement({position:{x:0, y:0},size:{width:750,height:950}},1.5);
  assert.ok(narrow.width <= 500);
});
