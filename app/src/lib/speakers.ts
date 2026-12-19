/** Map keys are the recognizer's zero-based speaker IDs, scoped to one meeting. */
export type SpeakerAliases = Record<string, string>;
type Voice = { source: string; speaker: number | null };
export type SpeakerSegment = Voice & { text: string };

function isMic(source: string): boolean {
  return source === "mic" || source === "Microphone";
}

export function editableSpeaker(seg: Voice): seg is Voice & { speaker: number } {
  return seg.speaker !== null && Number.isSafeInteger(seg.speaker) && seg.speaker >= 0;
}

// Keep the ID mapping and sanitization in sync with crates/wisp-core/src/export.rs.
export function speakerLetter(id: number): string {
  if (!Number.isSafeInteger(id) || id < 0) return "";
  let result = "";
  for (let n = id + 1; n > 0; n = Math.floor((n - 1) / 26)) {
    result = String.fromCharCode(65 + ((n - 1) % 26)) + result;
  }
  return result;
}

export function normalizeSpeakerName(name: string): string {
  const singleLine = name.replace(/[\p{Cc}\s\u202a-\u202e\u2066-\u2069]+/gu, " ").trim();
  return Array.from(singleLine).slice(0, 64).join("").trimEnd();
}

export function speakerName(seg: Voice, aliases: SpeakerAliases, me = "Me", them = "Them"): string {
  // Room-mic meetings have numbered voices. In dual capture the backend clears mic IDs.
  if (editableSpeaker(seg)) {
    const value = aliases[seg.speaker];
    return (value && normalizeSpeakerName(value)) || speakerLetter(seg.speaker);
  }
  if (isMic(seg.source)) return me;
  return seg.source.toLowerCase() === "system" ? them : "";
}

/** Collect only when the editor opens. A sample utterance helps identify voices post-meeting. */
export function speakerExamples(segments: SpeakerSegment[]): [number, string][] {
  const examples = new Map<number, string>();
  for (const seg of segments) {
    if (editableSpeaker(seg) && !examples.get(seg.speaker)) {
      examples.set(seg.speaker, seg.text.trim());
    }
  }
  return [...examples].sort(([a], [b]) => a - b);
}
