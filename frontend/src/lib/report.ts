// The facts that go into an error report. No names, folders or watermark text.

import type { AppConfig, QueueItem } from "./types";

export function reportFacts(config: AppConfig, items: QueueItem[]): Record<string, string> {
  const s = config.settings;
  const count = (of: (it: QueueItem) => string | null | undefined) => {
    const n = new Map<string, number>();
    for (const it of items) n.set(of(it) || "?", (n.get(of(it) || "?") ?? 0) + 1);
    return [...n].map(([k, v]) => `${v} ${k}`).join(", ") || "none";
  };
  return {
    Mode: config.mode,
    Images: count((it) => it.probe?.format),
    States: count((it) => it.status),
    Output: `${s.format}, ${s.lossless ? "lossless" : `quality ${s.quality}`}${s.target_kb ? `, up to ${s.target_kb} KB` : ""}${s.reencode ? "" : ", pixels kept"}`,
    Resize: s.resize.mode === "original" ? "off" : JSON.stringify(s.resize),
    Metadata: `${s.metadata}${s.preserve_icc ? ", color profile kept" : ""}`,
    Watermark: s.watermark.enabled ? s.watermark.kind : "off",
    Adjust: JSON.stringify(s.adjust),
    "Edited images": String(items.filter((it) => it.edit).length),
    "Watch folder": config.watch.enabled ? "on" : "off",
  };
}
