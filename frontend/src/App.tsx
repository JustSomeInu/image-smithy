import { useCallback, useEffect, useMemo, useReducer, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { open } from "@tauri-apps/plugin-dialog";

import * as ipc from "./lib/ipc";
import type { AppConfig, BatchSummary, Edit, EncodeSettings, Mode, QueueItem, WatchStatus } from "./lib/types";
import { DEFAULT_CONFIG, PRESETS, mergeConfig, savePreset } from "./lib/settings";
import { NO_EDIT, copyEdit, type CopyParts } from "./lib/edit";
import { only, selectRow, type SelectMods } from "./lib/selection";
import { NOTHING, maySleep, onFinish, outcomeOf, playDone, type Outcome } from "./lib/finish";
import { reportFacts } from "./lib/report";
import { EMPTY_QUEUE, convertedFiles, isConvertible, queueReducer } from "./lib/queue";
import { useShortcuts } from "./lib/shortcuts";
import { watermarkProblem, withWatermark } from "./lib/watermark";
import { basename, dirname, fileStamp, formatBytes, formatDelta, formatMs, joinPath } from "./lib/format";

import { Toolbar } from "./components/Toolbar";
import { QueueTable } from "./components/QueueTable";
import { ControlStrip } from "./components/simple/ControlStrip";
import { ActionFooter, type Totals } from "./components/ActionFooter";
import { AdvancedView } from "./components/advanced/AdvancedView";
import type { CopyScope } from "./components/advanced/EditBar";
import { DuplicatesDialog } from "./components/DuplicatesDialog";
import { DropOverlay } from "./components/DropOverlay";
import { ReportContext } from "./components/CopyReport";
import { SleepCountdown } from "./components/SleepCountdown";
import { Toast, type ToastData } from "./components/Toast";
import { applyLanguage, saveLanguage, savedLanguage, storedLanguage, t, tn, type Language } from "./lib/i18n";

const IMAGE_EXTENSIONS = ["png", "jpg", "jpeg", "jfif", "webp", "gif", "bmp", "tif", "tiff", "ico", "dng", "heic", "jxl"];
// Linux (GTK) file filters are case-sensitive; iPhones write `.HEIC`, cameras `.JPG`/`.DNG`.
const DIALOG_EXTENSIONS = [...IMAGE_EXTENSIONS, ...IMAGE_EXTENSIONS.map((e) => e.toUpperCase())];

export default function App() {
  const [config, setConfig] = useState<AppConfig>(DEFAULT_CONFIG);
  const [loaded, setLoaded] = useState(false);
  const [queue, dispatch] = useReducer(queueReducer, EMPTY_QUEUE);
  const [selection, setSelection] = useState(() => only(null));
  const selectedId = selection.current;
  const [running, setRunning] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [progress, setProgress] = useState<{ finished: number; total: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  const [toast, setToast] = useState<ToastData | null>(null);
  const [outName, setOutName] = useState("img-forge-out");

  const [showDuplicates, setShowDuplicates] = useState(false);

  const pathsRef = useRef(new Set<string>());
  useEffect(() => {
    pathsRef.current = new Set(queue.items.map((it) => it.path));
  }, [queue.items]);

  const notify = useCallback((message: string, tone: ToastData["tone"] = "info", action?: ToastData["action"], error?: string) => {
    setToast({ id: Date.now(), message, tone, action, error });
  }, []);
  const fail = useCallback((e: unknown) => notify(ipc.shownError(e), "error", undefined, ipc.errorMessage(e)), [notify]);
  const report = (error: string) => ipc.errorReport(error, queue.items.map((it) => it.path), reportFacts(config, queue.items));
  const closeToast = useCallback(() => setToast(null), []);

  const [language, setLanguage] = useState(savedLanguage);
  const chooseLanguage = useCallback((next: Language) => {
    saveLanguage(next);
    applyLanguage(next);
    setLanguage(next);
  }, []);

  // ---------------------------------------------------------------- config
  useEffect(() => {
    if (!ipc.isTauri()) {
      setLoaded(true);
      return;
    }
    ipc.getConfig()
      .then((stored) => {
        setConfig(mergeConfig(stored));
        // Smithy Hub may have restored another one.
        const chosen = storedLanguage(stored);
        if (chosen && chosen !== savedLanguage()) chooseLanguage(chosen);
      })
      .catch(() => {})
      .finally(() => setLoaded(true));
    ipc.defaultOutDirName().then(setOutName).catch(() => {});
  }, [chooseLanguage]);

  useEffect(() => {
    if (!loaded || !ipc.isTauri()) return;
    const t = setTimeout(() => ipc.putConfig({ ...config, language }).catch(fail), 400);
    return () => clearTimeout(t);
  }, [config, language, loaded, fail]);

  const update = useCallback((patch: Partial<AppConfig>) => setConfig((c) => ({ ...c, ...patch })), []);
  // Only a real change turns the preset into "Custom" (controls may re-emit the current value).
  const setSettings = useCallback(
    (settings: EncodeSettings) =>
      setConfig((c) => (JSON.stringify(settings) === JSON.stringify(c.settings) ? c : { ...c, settings, preset: "custom" })),
    [],
  );
  const applyPreset = useCallback((id: string) => {
    setConfig((c) => {
      const saved = c.user_presets.find((p) => p.id === id);
      if (saved) return { ...c, preset: id, settings: saved.settings };
      const preset = PRESETS.find((p) => p.id === id);
      return preset ? { ...c, preset: id, settings: preset.apply(c.settings) } : c;
    });
  }, []);
  const saveUserPreset = (name: string) => {
    const { presets, id } = savePreset(config.user_presets, name, config.settings);
    update({ user_presets: presets, preset: id });
    notify(t("Saved preset “{name}”.", { name }), "ok");
  };
  const deleteUserPreset = (id: string) => {
    const gone = config.user_presets.find((p) => p.id === id);
    if (!gone) return;
    update({ user_presets: config.user_presets.filter((p) => p.id !== id), preset: "custom" });
    notify(t("Deleted preset “{name}”.", { name: gone.name }), "info", {
      label: t("Undo"),
      run: () => {
        setConfig((c) => ({ ...c, user_presets: savePreset(c.user_presets, gone.name, gone.settings).presets }));
        closeToast();
      },
    });
  };

  // ---------------------------------------------------------------- events
  /** What the running batch wrote and what went wrong, for its end. */
  const batch = useRef<{ automatic: boolean; folder: string | null; errors: Set<string> }>({ automatic: false, folder: null, errors: new Set() });
  const onSummary = useRef<(s: BatchSummary) => void>(() => {});
  useEffect(() => {
    if (!ipc.isTauri()) return;
    const subs = [
      ipc.onProbe((e) => dispatch({ type: "probed", results: e.results })),
      ipc.onBatchProgress((e) => {
        dispatch({ type: "progress", updates: e.updates });
        for (const u of e.updates) {
          if (u.out_path && u.status !== "skipped") batch.current.folder ??= dirname(u.out_path);
          if (u.status === "failed" && u.message) batch.current.errors.add(u.message);
        }
        setProgress({ finished: e.finished, total: e.total });
      }),
      ipc.onBatchDone((s) => onSummary.current(s)),
    ];
    return () => subs.forEach((p) => p.then((off) => off()));
  }, []);

  // --------------------------------------------------------- when finished
  // Counts what is started or added, so a countdown to sleep notices new work.
  const work = useRef(0);
  const [sleepAfter, setSleepAfter] = useState<number | null>(null);
  const finished = (outcome: Outcome) => {
    const now = onFinish(batch.current.automatic ? NOTHING : config.when_done, outcome);
    if (now.sound) playDone();
    if (now.openFolder && batch.current.folder) ipc.openFolder(batch.current.folder).catch(fail);
    if (now.sleep) setSleepAfter(work.current);
  };

  // --------------------------------------------------------------- ingest
  const ingest = useCallback(
    async (paths: string[], outDir?: string) => {
      if (!paths.length) return;
      try {
        const files = (await ipc.expandPaths(paths)).filter((p) => !pathsRef.current.has(p));
        if (!files.length) {
          notify(t("No new supported images found."));
          return;
        }
        const items: QueueItem[] = files.map((path) => ({ id: crypto.randomUUID(), path, name: basename(path), status: "probing", outDir }));
        files.forEach((p) => pathsRef.current.add(p));
        work.current++;
        dispatch({ type: "add", items });
        // A pasted picture is what the user is working on: show it.
        setSelection((cur) => (cur.current != null && !outDir ? cur : only(items[0].id)));
        await ipc.probeFiles(items.map(({ id, path }) => ({ id, path })));
      } catch (e) {
        fail(e);
      }
    },
    [notify, fail],
  );

  // Full-window drag and drop of files and (nested) folders.
  const runningRef = useRef(false);
  runningRef.current = running || showDuplicates;
  useEffect(() => {
    if (!ipc.isTauri()) return;
    const off = getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "enter" || p.type === "over") setDragging(!runningRef.current);
      else if (p.type === "leave") setDragging(false);
      else if (p.type === "drop") {
        setDragging(false);
        if (!runningRef.current) ingest(p.paths);
      }
    });
    return () => {
      off.then((f) => f());
    };
  }, [ingest]);

  // Files opened with the app. They wait while the queue is locked.
  const locked = running || showDuplicates;
  useEffect(() => {
    if (!ipc.isTauri()) return;
    const take = () => {
      if (locked) notify(t("The opened images are added once this is finished."));
      else ipc.takeOpened().then(ingest).catch(() => {});
    };
    if (!locked) take();
    const off = ipc.onOpened(take);
    return () => {
      off.then((f) => f());
    };
  }, [locked, ingest, notify]);

  const addFiles = async () => {
    const picked = await open({ title: t("Add images"), multiple: true, directory: false, filters: [{ name: t("Images"), extensions: DIALOG_EXTENSIONS }] });
    if (picked) ingest(Array.isArray(picked) ? picked : [picked]);
  };
  const addFolder = async () => {
    const picked = await open({ title: t("Add folders"), multiple: true, directory: true });
    if (picked) ingest(Array.isArray(picked) ? picked : [picked]);
  };
  const pasting = useRef(false);
  const paste = async () => {
    if (running) return notify(t("Wait for the batch to finish, then paste."));
    if (pasting.current) return;
    pasting.current = true;
    try {
      const { paths, out_dir } = await ipc.pasteImages(fileStamp(new Date()));
      if (out_dir) notify(t("Added {name}. Its converted copy goes to {folder}", { name: basename(paths[0]), folder: config.output_dir ?? out_dir }), "ok");
      await ingest(paths, out_dir ?? undefined);
    } catch (e) {
      ipc.isEmpty(e) ? notify(ipc.shownError(e)) : fail(e);
    } finally {
      pasting.current = false;
    }
  };
  const clearQueue = () => {
    dispatch({ type: "clear" });
    setSelection(only(null));
    setProgress(null);
  };
  const removeItems = (gone: ReadonlySet<string>) => {
    dispatch({ type: "remove", ids: gone });
    setSelection((cur) => {
      if (cur.current != null && gone.has(cur.current)) return only(null);
      return { ...cur, ids: new Set([...cur.ids].filter((id) => !gone.has(id))) };
    });
  };
  const removeDuplicates = (ids: ReadonlySet<string>) => {
    const items = queue.items.filter((it) => ids.has(it.id));
    removeItems(ids);
    setShowDuplicates(false);
    notify(tn(items.length, "Took 1 image out of the queue. The file is untouched.", "Took {n} images out of the queue. The files are untouched."), "ok", {
      label: t("Undo"),
      run: () => {
        dispatch({ type: "restore", items });
        closeToast();
      },
    });
  };

  // ------------------------------------------------------------------ text
  const [reading, setReading] = useState(false);
  useEffect(() => {
    if (!ipc.isTauri()) return;
    const off = ipc.onTextProgress((n) => notify(t("Downloading the text recognition, only this once… {n}%", { n })));
    return () => {
      off.then((f) => f());
    };
  }, [notify]);
  const copyText = async (item: QueueItem, download = false) => {
    if (reading) return;
    setReading(true);
    try {
      const lines = await ipc.copyText(item.path, item.edit, download);
      lines ? notify(tn(lines, "Text copied (1 line)", "Text copied ({n} lines)"), "ok") : notify(t("No text found in the picture"));
    } catch (e) {
      if (!ipc.needsDownload(e)) fail(e);
      else
        notify(t("Copying text needs the text recognition, a single download of 10 MB. The pictures stay on this computer."), "info", {
          label: t("Download"),
          run: () => copyText(item, true),
        });
    } finally {
      setReading(false);
    }
  };

  // ---------------------------------------------------------------- output
  const pickOutput = async () => {
    const dir = await open({ title: t("Output folder"), directory: true, multiple: false, defaultPath: config.output_dir ?? undefined });
    if (typeof dir === "string") update({ output_dir: dir });
  };
  const outputFolder = useCallback(
    (forPath?: string) => {
      if (config.output_dir) return config.output_dir;
      const first = queue.items[0];
      if (!forPath && first?.outDir) return first.outDir;
      const src = forPath ?? first?.path;
      return src ? joinPath(dirname(src), outName) : null;
    },
    [config.output_dir, queue.items, outName],
  );
  const openOutput = (forPath?: string) => {
    const dir = outputFolder(forPath);
    if (!dir) return notify(t("Add images first: output goes next to each source by default."));
    ipc.openFolder(dir).catch(fail);
  };

  // ----------------------------------------------------------------- batch
  onSummary.current = (s: BatchSummary) => {
    const parts = [t("{n} converted", { n: s.done + s.kept })];
    if (s.kept) parts.push(t("{n} kept original", { n: s.kept }));
    if (s.skipped) parts.push(t("{n} skipped", { n: s.skipped }));
    if (s.failed) parts.push(t("{n} failed", { n: s.failed }));
    if (s.over_target) parts.push(t("{n} over {kb} KB", { n: s.over_target, kb: config.settings.target_kb }));
    if (s.cancelled) parts.push(t("{n} cancelled", { n: s.cancelled }));
    const saved = s.output_bytes ? ` · ${formatBytes(s.input_bytes)} → ${formatBytes(s.output_bytes)} (${formatDelta(s.input_bytes, s.output_bytes)})` : "";
    const { folder, errors } = batch.current;
    notify(
      `${parts.join(" · ")}${saved} ${t("in {time}", { time: formatMs(s.ms) })}`,
      s.failed ? "error" : s.cancelled ? "info" : "ok",
      s.done + s.kept > 0 ? { label: t("Open"), run: () => (folder ? ipc.openFolder(folder).catch(fail) : openOutput()) } : undefined,
      s.failed ? `${s.failed} of ${s.total} failed: ${[...errors].slice(0, 5).join("; ")}` : undefined,
    );
    finished(outcomeOf(s));
  };

  const convert = async (items: QueueItem[], automatic = false) => {
    if (!items.length) return;
    const problem = watermarkProblem(config.settings.watermark);
    if (problem) return notify(problem, "error");
    work.current++;
    batch.current = { automatic, folder: null, errors: new Set() };
    dispatch({ type: "queued", ids: items.map((it) => it.id) });
    setProgress({ finished: 0, total: items.length });
    setRunning(true);
    setCancelling(false);
    try {
      const { settings, text } = await withWatermark(config.settings);
      await ipc.startBatch({
        items: items.map(({ id, path, edit, outDir }) => ({ id, path, edit, out_dir: outDir })),
        settings,
        watermark_text: text,
        output_dir: config.output_dir,
        template: config.template,
        collision: config.collision,
        keep_smaller_only: config.keep_smaller_only,
      });
    } catch (e) {
      dispatch({ type: "unqueued" });
      fail(e);
      finished("failed");
    } finally {
      setRunning(false);
      setCancelling(false);
    }
  };
  const convertAll = () => convert(queue.items.filter(isConvertible));

  // ---------------------------------------------------------- watch folder
  const [watchStatus, setWatchStatus] = useState<WatchStatus | null>(null);
  const [found, setFound] = useState<string[]>([]);
  useEffect(() => {
    if (!ipc.isTauri()) return;
    const subs = [ipc.onWatchStatus(setWatchStatus), ipc.onWatchFound((paths) => setFound((f) => [...f, ...paths]))];
    return () => subs.forEach((p) => p.then((off) => off()));
  }, []);
  const watched = config.watch.enabled ? config.watch.dir : null;
  useEffect(() => {
    if (loaded && ipc.isTauri()) ipc.watchFolder(watched).catch(fail);
  }, [loaded, watched, fail]);
  // New pictures wait for a running batch or an open dialog, then are converted on their own.
  const busyWatching = useRef(false);
  const convertFound = async (paths: string[]) => {
    const known = new Map(queue.items.map((it) => [it.path, it]));
    const items = [...new Set(paths)].map((path): QueueItem => known.get(path) ?? { id: crypto.randomUUID(), path, name: basename(path), status: "probing" });
    const fresh = items.filter((it) => !known.has(it.path));
    fresh.forEach((it) => pathsRef.current.add(it.path));
    dispatch({ type: "add", items: fresh });
    setSelection((cur) => (cur.current != null ? cur : only(items[0].id)));
    await ipc.probeFiles(items.map(({ id, path }) => ({ id, path })));
    if (runningRef.current) return setFound((f) => [...paths, ...f]);
    await convert(items, true);
  };
  useEffect(() => {
    if (!found.length || locked || busyWatching.current) return;
    busyWatching.current = true;
    setFound([]);
    convertFound(found)
      .catch(fail)
      .finally(() => {
        busyWatching.current = false;
        // Whatever came in meanwhile.
        setFound((f) => [...f]);
      });
  });

  const cancel = () => {
    setCancelling(true);
    ipc.cancelBatch().catch(() => {});
  };

  const busy = running || showDuplicates || found.length > 0;
  const sleeping = sleepAfter !== null && maySleep({ atEnd: sleepAfter, now: work.current, busy });
  const endCountdown = () => {
    setSleepAfter(null);
    if (sleepAfter !== null && maySleep({ atEnd: sleepAfter, now: work.current, busy })) ipc.sleepNow().catch(fail);
  };

  // --------------------------------------------------- send to another app
  const [targets, setTargets] = useState<ipc.SendTarget[]>([]);
  const converted = useMemo(() => (running ? [] : convertedFiles(queue.items)), [running, queue.items]);
  useEffect(() => {
    let current = true;
    if (!converted.length) setTargets([]);
    else ipc.sendTargets(converted).then((found) => current && setTargets(found), () => current && setTargets([]));
    return () => {
      current = false;
    };
  }, [converted]);
  const send = (to: ipc.SendTarget) =>
    ipc.sendTo(to.id, converted).then(() => notify(t("Sent to {name}", { name: to.name }), "ok"), fail);

  // ------------------------------------------------------------- shortcuts
  const moveSelection = (delta: number) => {
    if (!queue.items.length) return;
    const at = selectedId != null ? queue.index.get(selectedId) : undefined;
    const next = at == null ? 0 : Math.max(0, Math.min(queue.items.length - 1, at + delta));
    setSelection(only(queue.items[next].id));
  };
  const removeSelected = () => {
    const at = selectedId != null ? queue.index.get(selectedId) : undefined;
    if (running || at == null) return;
    dispatch({ type: "remove", ids: selection.ids });
    const kept = (it: QueueItem) => !selection.ids.has(it.id);
    setSelection(only((queue.items.slice(at).find(kept) ?? queue.items.slice(0, at).reverse().find(kept))?.id ?? null));
  };

  // ----------------------------------------------------------------- edits
  const editSelected = (edit: Edit, drag?: string) =>
    selectedId != null && !running && dispatch({ type: "edit", edits: [{ id: selectedId, edit }], drag: drag && `${selectedId} ${drag}` });
  const undoEdit = () => !running && dispatch({ type: "undoEdit" });
  const undoAction = { label: t("Undo"), run: () => (dispatch({ type: "undoEdit" }), closeToast()) };
  const editable = (it: QueueItem) => isConvertible(it) && it.probe != null;
  const copyTargets = (scope: CopyScope) =>
    queue.items.filter((it) => it.id !== selectedId && editable(it) && (scope === "all" || selection.ids.has(it.id)));
  const copyEdits = (parts: CopyParts, scope: CopyScope) => {
    if (!selected?.probe || running) return;
    const from = { edit: selected.edit ?? NO_EDIT, width: selected.probe.width, height: selected.probe.height };
    const to = copyTargets(scope);
    dispatch({
      type: "edit",
      edits: to.map((it) => ({ id: it.id, edit: copyEdit(from, { edit: it.edit ?? NO_EDIT, width: it.probe!.width, height: it.probe!.height }, parts) })),
    });
    const what = [parts.crop && t("crop"), parts.rotation && t("rotation"), parts.adjust && t("colors")].filter(Boolean).join(", ");
    notify(tn(to.length, "Copied to 1 image: {what}.", "Copied to {n} images: {what}.", { what }), "ok", undoAction);
  };
  const resetAllEdits = () => {
    const edited = queue.items.filter((it) => it.edit);
    dispatch({ type: "edit", edits: edited.map((it) => ({ id: it.id, edit: undefined })) });
    notify(tn(edited.length, "Reset 1 image.", "Reset {n} images."), "info", undoAction);
  };
  useShortcuts({
    addFiles: () => !running && addFiles(),
    addFolder: () => !running && addFolder(),
    paste,
    convert: () => !running && convertAll(),
    move: moveSelection,
    remove: removeSelected,
    selectAll: () => setSelection((cur) => ({ ...cur, current: cur.current ?? queue.items[0]?.id ?? null, ids: new Set(queue.items.map((it) => it.id)) })),
    undo: undoEdit,
  }, !showDuplicates && !sleeping);

  // --------------------------------------------------------------- derived
  const totals: Totals = useMemo(() => {
    let queuedBytes = 0;
    let doneIn = 0;
    let doneOut = 0;
    let convertible = 0;
    for (const it of queue.items) {
      if (!isConvertible(it)) continue;
      convertible++;
      queuedBytes += it.probe?.bytes ?? 0;
      if (it.outBytes != null && (it.status === "done" || it.status === "kept")) {
        doneIn += it.probe?.bytes ?? 0;
        doneOut += it.outBytes;
      }
    }
    return { queuedBytes, doneIn, doneOut, convertible };
  }, [queue.items]);

  const gpsCount = useMemo(() => queue.items.reduce((n, it) => n + (it.probe?.metadata.has_gps ? 1 : 0), 0), [queue.items]);
  const selected = selectedId != null ? queue.items[queue.index.get(selectedId) ?? -1] ?? null : null;
  const readable = queue.items.filter(isConvertible);
  const noDuplicates = queue.items.some((it) => it.status === "probing")
    ? t("Wait until all images are read")
    : readable.length < 2
      ? t("Add at least two images first")
      : null;
  const setMode = (mode: Mode) => update({ mode });
  const cores = typeof navigator !== "undefined" ? navigator.hardwareConcurrency || 4 : 4;

  const table = (compact: boolean) => (
    <QueueTable
      items={queue.items}
      selectedId={selectedId}
      selectedIds={selection.ids}
      onSelect={(id, mods: SelectMods) => setSelection((cur) => selectRow(cur, queue.items.map((it) => it.id), id, mods))}
      onRemove={(id) => removeItems(new Set([id]))}
      onCopyText={copyText}
      reading={reading}
      compact={compact}
      running={running}
      onAddFiles={addFiles}
      sort={queue.sort}
      onSort={(key) => dispatch({ type: "sort", key })}
    />
  );

  return (
    <ReportContext.Provider value={report}>
    <div className="flex h-full flex-col">
      <div className="contents" {...(showDuplicates || sleeping ? { inert: "" } : {})}>
        <Toolbar
          mode={config.mode}
          onMode={setMode}
          preset={config.preset}
          userPresets={config.user_presets}
          onPreset={applyPreset}
          onSavePreset={saveUserPreset}
          onDeletePreset={deleteUserPreset}
          outputDir={config.output_dir}
          defaultOutName={outName}
          onPickOutput={pickOutput}
          onResetOutput={() => update({ output_dir: null })}
          onOpenOutput={() => openOutput()}
          onAddFiles={addFiles}
          onAddFolder={addFolder}
          onPaste={paste}
          onDuplicates={() => setShowDuplicates(true)}
          noDuplicates={noDuplicates}
          onClear={clearQueue}
          count={queue.items.length}
          running={running}
          cores={cores}
          updateNotice={config.update_notice}
          language={language}
          onLanguage={chooseLanguage}
        />

        <main className="flex min-h-0 flex-1 gap-3 p-3">
          {config.mode === "simple" ? (
            <div className="flex min-w-0 flex-1 flex-col gap-3">
              {table(false)}
              <ControlStrip settings={config.settings} onChange={setSettings} gpsCount={gpsCount} disabled={running} />
            </div>
          ) : (
            <>
              <div className="flex w-[400px] flex-none max-[1200px]:w-[232px] flex-col">{table(true)}</div>
              <AdvancedView
                item={selected}
                config={config}
                onSettings={setSettings}
                onConfig={update}
                onEdit={editSelected}
                targets={{
                  selected: copyTargets("selected").length,
                  all: copyTargets("all").length,
                  edited: queue.items.reduce((n, it) => n + (it.edit ? 1 : 0), 0),
                  onCopy: copyEdits,
                  onResetAll: resetAllEdits,
                  canUndo: queue.undo.length > 0,
                  onUndo: undoEdit,
                  onCopyText: () => selected && copyText(selected),
                  reading,
                }}
                gpsCount={gpsCount}
                watchStatus={watchStatus}
                disabled={running}
                total={queue.items.length}
                index={selectedId ? (queue.index.get(selectedId) ?? 0) + 1 : 1}
              />
            </>
          )}
        </main>

        <ActionFooter
          totals={totals}
          running={running}
          cancelling={cancelling}
          progress={progress}
          keepSmaller={config.keep_smaller_only}
          onKeepSmaller={(keep_smaller_only) => update({ keep_smaller_only })}
          targets={targets}
          onSend={send}
          onConvert={convertAll}
          onCancel={cancel}
        />

      </div>
      {showDuplicates && <DuplicatesDialog items={readable} onTakeOut={removeDuplicates} onClose={() => setShowDuplicates(false)} />}
      <DropOverlay visible={dragging} />
      {sleeping && <SleepCountdown onCancel={() => setSleepAfter(null)} onEnd={endCountdown} />}
      <Toast toast={toast} onClose={closeToast} />
    </div>
    </ReportContext.Provider>
  );
}
