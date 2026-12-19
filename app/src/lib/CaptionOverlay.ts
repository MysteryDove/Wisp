// One-way snapshots from the existing session. Never store captions in localStorage or put
// transcript text in a URL. Only the main window owns the settings and the audio pipeline.
export const CAPTIONS = "captions";
export const READY = "wisp:captions-ready";
export const UPDATE = "wisp:captions-update";

export type CaptionSegment = {
  id: number;
  source: string;
  text: string;
  speaker: number | null;
  isFinal: boolean;
};

export type CaptionRow = { key: string; text: string; label: string; color: string; draft: boolean };
export type Settings = { size: number; opacity: number; lines: number };
export type CaptionSnapshot = Settings & {
  running: boolean;
  locked: boolean;
  locale: keyof typeof copy;
  rows: CaptionRow[];
};

// The transcript's speaker hues, lightened for the dark caption background.
const palette = ["#ffb18e", "#83e1cf", "#c3b1ff", "#ffda82", "#ffaccc", "#9fcaff"];

export function captionRows(
  segments: readonly CaptionSegment[],
  lines: number,
  label: (segment: CaptionSegment) => string,
): CaptionRow[] {
  // The live view already merges drafts and finals by (source,id). Don't iterate a whole
  // multi-hour session on each edit or send private history to the caption window.
  const rows: CaptionRow[] = [];
  for (let i = segments.length - 1; i >= 0 && rows.length < lines; --i) {
    const s = segments[i];
    const text = s.text.trim();
    if (!text) continue;
    rows.unshift({
      key: `${s.source}:${s.id}`,
      text,
      label: label(s),
      color: s.speaker != null ? palette[s.speaker % palette.length]
        : s.source === "Microphone" ? "#a7e794" : "#d6d1c8",
      draft: !s.isFinal,
    });
  }
  return rows;
}

export function captionSettings(value: string | null): Settings {
  const prefs = { size: 24, opacity: 88, lines: 3 };
  try {
    const data = JSON.parse(value || "{}");
    if (Number.isInteger(data.size) && data.size >= 16 && data.size <= 44) prefs.size = data.size;
    if (Number.isInteger(data.opacity) && data.opacity >= 25 && data.opacity <= 100) prefs.opacity = data.opacity;
    if ([1, 2, 3].includes(data.lines)) prefs.lines = data.lines;
  } catch { /* Keep safe defaults for unavailable or corrupt storage. */ }
  return prefs;
}

type WorkArea = { position: { x: number; y: number }; size: { width: number; height: number } };
export function placement(area: WorkArea, scale: number) {
  const width = Math.max(320, Math.min(860, Math.floor(area.size.width / scale) - 40));
  const height = 192;
  return {
    width, height,
    x: Math.round((area.position.x + area.size.width / 2) / scale - width / 2),
    y: Math.round((area.position.y + area.size.height) / scale - height - 36),
  };
}

export const copy = {
  en: {
    title: "Floating captions", open: "Show floating captions", close: "Close floating captions",
    settings: "Caption settings", size: "Font size", opacity: "Background opacity", lines: "Recent turns",
    locked: "Click through", help: "Turn off here to move or resize the window. Closing it also resets click-through.",
    idle: "Start transcription in Wisp", listening: "Listening…", ended: "Finished", live: "Live",
    move: "Drag to move", resize: "Drag to resize", error: "Could not update the caption window",
  },
  "zh-Hans": {
    title: "字幕浮窗", open: "打开字幕浮窗", close: "关闭字幕浮窗",
    settings: "浮窗设置", size: "字体大小", opacity: "背景不透明度", lines: "最近发言数",
    locked: "鼠标穿透", help: "在这里取消穿透，即可拖动或缩放浮窗。关闭浮窗也会重置穿透。",
    idle: "在 Wisp 主窗口开始转写", listening: "正在聆听…", ended: "已结束", live: "实时",
    move: "拖动浮窗", resize: "拖动调整大小", error: "无法更新字幕浮窗",
  },
  "zh-Hant": {
    title: "字幕浮窗", open: "開啟字幕浮窗", close: "關閉字幕浮窗",
    settings: "浮窗設定", size: "字型大小", opacity: "背景不透明度", lines: "最近發言數",
    locked: "滑鼠穿透", help: "在此取消穿透，即可移動或縮放浮窗。關閉浮窗也會重設穿透。",
    idle: "在 Wisp 主視窗開始轉錄", listening: "正在聆聽…", ended: "已結束", live: "即時",
    move: "拖曳浮窗", resize: "拖曳調整大小", error: "無法更新字幕浮窗",
  },
};
