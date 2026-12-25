// App-wide keyboard shortcuts.

import { useEffect, useRef } from "react";
import { t } from "./i18n";

const MAC = typeof navigator !== "undefined" && /Mac/i.test(navigator.platform);

/** Shortcut as shown in tooltips: "⌘⇧O" on macOS, "Ctrl+Shift+O" elsewhere. */
export const modHint = (key: string, shift = false) => (MAC ? `⌘${shift ? "⇧" : ""}${key}` : `${t("Ctrl")}+${shift ? `${t("Shift")}+` : ""}${key}`);

export interface ShortcutActions {
  addFiles: () => void;
  addFolder: () => void;
  paste: () => void;
  convert: () => void;
  /** Move the queue selection by `delta` rows. */
  move: (delta: number) => void;
  remove: () => void;
  selectAll: () => void;
  undo: () => void;
}

/** Typing, sliders, dropdowns and open menus keep their own keys. */
const isControl = (el: HTMLElement) => ["INPUT", "SELECT", "TEXTAREA"].includes(el.tagName);
const isTextField = (el: HTMLElement) =>
  el.tagName === "TEXTAREA" || (el.tagName === "INPUT" && !["range", "checkbox"].includes((el as HTMLInputElement).type));

/** `enabled` is false while a dialog covers the queue. */
export function useShortcuts(actions: ShortcutActions, enabled: boolean) {
  const latest = useRef(actions);
  latest.current = actions;
  useEffect(() => {
    if (!enabled) return;
    const onKey = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement;
      const a = latest.current;
      let run: (() => void) | null = null;
      if ((MAC ? e.metaKey : e.ctrlKey) && !e.altKey) {
        if (e.repeat || isTextField(target)) return;
        if (e.key.toLowerCase() === "o") run = e.shiftKey ? a.addFolder : a.addFiles;
        else if (e.key.toLowerCase() === "v" && !e.shiftKey) run = a.paste;
        else if (e.key === "Enter") run = a.convert;
        else if (e.key.toLowerCase() === "a") run = a.selectAll;
        else if (e.key.toLowerCase() === "z" && !e.shiftKey) run = a.undo;
      } else if (!e.metaKey && !e.ctrlKey && !e.altKey && !e.shiftKey && !isControl(target)) {
        if (e.key === "ArrowDown") run = () => a.move(1);
        else if (e.key === "ArrowUp") run = () => a.move(-1);
        else if (e.key === "Delete" || e.key === "Backspace") run = a.remove;
      }
      if (!run) return;
      e.preventDefault();
      run();
    };
    // Paste chosen from the macOS Edit menu, which may also swallow the key.
    const onPaste = (e: ClipboardEvent) => {
      if (e.target instanceof HTMLElement && isTextField(e.target)) return;
      e.preventDefault();
      latest.current.paste();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("paste", onPaste);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("paste", onPaste);
    };
  }, [enabled]);
}
