import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { ImageOff, Loader2, MoveHorizontal } from "lucide-react";
import * as ipc from "../../lib/ipc";
import type { Edit, EncodeSettings, HideStyle, PreviewResult, PreviewSource, QueueItem } from "../../lib/types";
import {
  NO_EDIT,
  cropPixels,
  editedDimensions,
  fitRatio,
  guessRatio,
  isEdited,
  ratioValue,
  resizeCrop,
  straightSize,
  toView,
  viewTransform,
  withViewCrop,
  type CopyParts,
  type RatioKey,
  type Rect,
} from "../../lib/edit";
import { withWatermark } from "../../lib/watermark";
import { formatBytes, formatDelta, formatDims, formatMs } from "../../lib/format";
import { CopyReport } from "../CopyReport";
import { Segmented } from "../ui/Segmented";
import { CropOverlay } from "./CropOverlay";
import { HideOverlay } from "./HideOverlay";
import { EditBar, type EditTargets, type EditTool } from "./EditBar";
import { msg, t } from "../../lib/i18n";
import { tm } from "../../lib/messages";

type Zoom = "fit" | 1 | 2 | 4;
const DEBOUNCE_MS = 300;

interface Props {
  item: QueueItem | null;
  settings: EncodeSettings;
  /** Steps with the same `drag` in a row are undone together. */
  onEdit: (e: Edit, drag?: string) => void;
  targets: EditTargets;
  disabled: boolean;
}

/** An open crop: the ratio being held, and the edit to go back to on Cancel. */
interface Cropping {
  before: Edit;
  key: RatioKey;
  tall: boolean;
}

/**
 * Draggable before/after comparison. "100%" maps one image pixel to one
 * device pixel; the encoded side is always drawn at the source's display size
 * so resized output is compared like-for-like. Both sides show the image's
 * crop and rotation; while cropping, the whole image is shown instead.
 */
export function SplitViewer({ item, settings, onEdit, targets, disabled }: Props) {
  const path = item && item.status !== "probing" && item.status !== "invalid" ? item.path : null;
  const [source, setSource] = useState<PreviewSource | null>(null);
  const [encoded, setEncoded] = useState<{ result: PreviewResult; shapeKey: string; hideKey: string } | null>(null);
  const [loadingSource, setLoadingSource] = useState(false);
  const [encoding, setEncoding] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [zoom, setZoom] = useState<Zoom>("fit");
  const [split, setSplit] = useState(0.5);
  const [pan, setPan] = useState({ x: 0, y: 0 });
  const [view, setView] = useState({ w: 0, h: 0 });
  const viewport = useRef<HTMLDivElement>(null);
  const seq = useRef(0);
  const edit = item?.edit ?? NO_EDIT;
  const [cropState, setCropping] = useState<Cropping | null>(null);
  const [copyParts, setCopyParts] = useState<CopyParts | null>(null);
  const [tool, setTool] = useState<EditTool | null>(null);
  const [hideStyle, setHideStyle] = useState<HideStyle>("pixelate");
  /** The selected hidden area. */
  const [area, setArea] = useState<number | null>(null);
  const cropping = disabled ? null : cropState;
  const hiding = tool === "hide" && !disabled && !cropping;

  // Load the selected source once per selection.
  useEffect(() => {
    setSource(null);
    setEncoded(null);
    setCropping(null);
    setArea(null);
    setError(null);
    setPan({ x: 0, y: 0 });
    if (!path) return;
    let live = true;
    setLoadingSource(true);
    ipc.previewSource(path)
      .then((s) => live && setSource(s))
      .catch((e) => live && setError(ipc.errorMessage(e)))
      .finally(() => live && setLoadingSource(false));
    return () => {
      live = false;
    };
  }, [path]);

  // A batch converts what is on screen, so it also closes an open crop.
  useEffect(() => {
    if (disabled) setCropping(null);
  }, [disabled]);

  // Debounced in-memory encode whenever the settings or edits change (not while cropping).
  const settingsKey = JSON.stringify(settings);
  const editKey = JSON.stringify(edit);
  const moved = { ...edit, adjust: undefined, hide: undefined };
  const shapeKey = JSON.stringify(moved);
  const hideKey = JSON.stringify(edit.hide ?? []);
  const paused = cropping != null;
  useEffect(() => {
    if (!path) return;
    const mine = ++seq.current;
    if (paused) {
      setEncoding(false);
      return;
    }
    setEncoding(true);
    const t = setTimeout(() => {
      withWatermark(settings)
        .then((w) => ipc.previewEncode(path, edit, w.settings, w.text, mine))
        .then((r) => {
          if (mine !== seq.current) return;
          setEncoded({ result: r, shapeKey, hideKey });
          setError(null);
        })
        .catch((e) => {
          if (mine !== seq.current || ipc.isStale(e)) return;
          setError(ipc.errorMessage(e));
          setEncoded(null);
        })
        .finally(() => mine === seq.current && setEncoding(false));
    }, DEBOUNCE_MS);
    return () => clearTimeout(t);
    // settingsKey and editKey capture every field of `settings` and `edit`.
  }, [path, settingsKey, editKey, paused]);
  // An encode of an older crop or rotation would be drawn in the wrong shape.
  const result = encoded?.shapeKey === shapeKey ? encoded.result : null;

  useLayoutEffect(() => {
    const el = viewport.current;
    if (!el) return;
    const ro = new ResizeObserver(([entry]) => setView({ w: entry.contentRect.width, h: entry.contentRect.height }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // Geometry.
  const srcW = source?.width ?? 0;
  const srcH = source?.height ?? 0;
  const shown = cropping ? { ...edit, crop: null } : edit;
  const [W, H] = editedDimensions(srcW, srcH, shown);
  // The image the crop is measured on.
  const [baseW, baseH] = straightSize(srcW, srcH, edit);
  // Room for the crop handles at the image's edges.
  const pad = cropping ? 24 : 0;
  const dpr = window.devicePixelRatio || 1;
  const scale = !W || !H || !view.w ? 1 : zoom === "fit" || cropping ? Math.min((view.w - pad) / W, (view.h - pad) / H) : zoom / dpr;
  const dw = W * scale;
  const dh = H * scale;
  const maxPan = { x: Math.max(0, (dw - view.w) / 2), y: Math.max(0, (dh - view.h) / 2) };
  const clampPan = useCallback(
    (p: { x: number; y: number }) => ({ x: Math.max(-maxPan.x, Math.min(maxPan.x, p.x)), y: Math.max(-maxPan.y, Math.min(maxPan.y, p.y)) }),
    [maxPan.x, maxPan.y],
  );
  useEffect(() => setPan((p) => clampPan(p)), [clampPan]);
  const left = (view.w - dw) / 2 + pan.x;
  const top = (view.h - dh) / 2 + pan.y;
  const pannable = maxPan.x > 0 || maxPan.y > 0;
  const pixelated = scale * dpr >= 2;

  // Drag: the handle (or anywhere, when not pannable) moves the split; else pan.
  const drag = useRef<{ kind: "split" | "pan"; x: number; y: number; pan: { x: number; y: number } } | null>(null);
  const splitFromEvent = (clientX: number) => {
    const rect = viewport.current!.getBoundingClientRect();
    setSplit(Math.max(0, Math.min(1, (clientX - rect.left) / rect.width)));
  };
  const onPointerDown = (e: React.PointerEvent) => {
    if (e.button !== 0 || !source || cropping || hiding) return;
    const onHandle = (e.target as HTMLElement).closest("[data-handle]");
    const kind = onHandle || !pannable ? "split" : "pan";
    drag.current = { kind, x: e.clientX, y: e.clientY, pan };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    if (kind === "split") splitFromEvent(e.clientX);
  };
  const onPointerMove = (e: React.PointerEvent) => {
    const d = drag.current;
    if (!d) return;
    if (d.kind === "split") splitFromEvent(e.clientX);
    else setPan(clampPan({ x: d.pan.x + e.clientX - d.x, y: d.pan.y + e.clientY - d.y }));
  };
  const onPointerUp = () => {
    drag.current = null;
  };
  const onWheel = (e: React.WheelEvent) => {
    if (pannable) setPan((p) => clampPan({ x: p.x - e.deltaX, y: p.y - e.deltaY }));
  };

  // Cropping.
  const cropRect = toView(cropPixels(edit, baseW, baseH), baseW, baseH, edit);
  const setCropRect = (r: Rect) => onEdit(withViewCrop(edit, r, baseW, baseH));
  const cropRatio = cropping && ratioValue(cropping.key, cropping.tall, W, H);
  const startCrop = () => setCropping({ before: edit, ...(edit.crop ? guessRatio(cropRect) : { key: "free", tall: false }) });
  const cancelCrop = () => {
    if (cropping) onEdit({ ...cropping.before, adjust: edit.adjust });
    setCropping(null);
  };
  const setRatio = (key: RatioKey, tall: boolean) => {
    setCropping((c) => c && { ...c, key, tall });
    const ratio = ratioValue(key, tall, W, H);
    if (ratio) setCropRect(fitRatio(ratio, W, H, cropRect.x + cropRect.w / 2, cropRect.y + cropRect.h / 2));
  };

  const boxStyle: React.CSSProperties = { position: "absolute", left, top, width: dw, height: dh };
  const imgStyle: React.CSSProperties = {
    position: "absolute",
    left: 0,
    top: 0,
    maxWidth: "none",
    imageRendering: pixelated ? "pixelated" : "auto",
    pointerEvents: "none",
  };
  const grew = result && result.bytes > result.input_bytes;
  const resized = result && source && (result.width !== W || result.height !== H);

  return (
    <section className="panel flex min-h-0 min-w-0 flex-1 flex-col">
      <div className="flex flex-none items-center gap-3 border-b border-line px-3 py-2">
        <span className="text-[11px] font-semibold uppercase tracking-[0.16em] text-muted max-[1200px]:hidden">{t("Inspector")}</span>
        <span className="num truncate text-[11px] text-dim" title={item?.path}>
          {item?.name ?? t("No image selected")}
        </span>
        <span className="ml-auto" />
        {((encoding && !paused) || loadingSource) && <Loader2 size={13} strokeWidth={1.5} className="spin text-accent" />}
        <Segmented<Zoom>
          label={t("Zoom")}
          value={cropping ? "fit" : zoom}
          disabled={cropping != null}
          options={[
            { value: "fit", label: t("Fit") },
            { value: 1, label: "100%" },
            { value: 2, label: "200%" },
            { value: 4, label: "400%" },
          ]}
          onChange={(z) => {
            setZoom(z);
            setPan({ x: 0, y: 0 });
          }}
        />
      </div>

      {source && (
        <EditBar
          edit={edit}
          onEdit={onEdit}
          width={srcW}
          height={srcH}
          disabled={disabled}
          targets={targets}
          onStartCrop={startCrop}
          parts={copyParts}
          onParts={setCopyParts}
          tool={tool}
          onTool={(next) => (setTool(next), setArea(null))}
          hide={{
            style: (area != null && edit.hide?.[area]?.style) || hideStyle,
            onStyle: (style) => {
              setHideStyle(style);
              if (area != null && edit.hide?.[area]) onEdit({ ...edit, hide: edit.hide.map((a, i) => (i === area ? { ...a, style } : a)) });
            },
            onRemoveAll: () => {
              const { hide: _, ...rest } = edit;
              setArea(null);
              onEdit(rest);
            },
          }}
          crop={
            cropping && {
              rect: cropRect,
              ratioKey: cropping.key,
              tall: cropping.tall,
              onRatio: setRatio,
              onSide: (side, px) => px && setCropRect(resizeCrop(cropRect, side, px, cropRatio, W, H)),
              onCancel: cancelCrop,
              onDone: () => setCropping(null),
            }
          }
        />
      )}

      <div
        ref={viewport}
        className={`relative min-h-0 flex-1 overflow-hidden bg-bg ${cropping || hiding ? "" : pannable ? "cursor-grab active:cursor-grabbing" : "cursor-ew-resize"}`}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={onPointerUp}
        onWheel={onWheel}
        onDoubleClick={() => setSplit(0.5)}
      >
        {!path ? (
          <Empty text={item ? tm(item.message ?? msg("This file could not be read")) : t("Select an image in the queue")} error={item?.status === "invalid" ? item.message : undefined} />
        ) : !source ? (
          error ? <Empty text={tm(error)} error={error} /> : <Empty text={t("Decoding…")} spinner />
        ) : (
          <>
            {result && !cropping && (
              <div style={boxStyle}>
                <img src={result.after} alt={t("Encoded preview")} style={{ ...imgStyle, width: dw, height: dh }} draggable={false} />
              </div>
            )}
            {/* Until the encode is ready, the original fills both sides. */}
            <div className="absolute inset-0" style={{ clipPath: result && !cropping ? `inset(0 ${(1 - (hiding ? 0 : split)) * 100}% 0 0)` : undefined }}>
              <div style={{ ...boxStyle, overflow: "hidden" }}>
                <img
                  src={source.before}
                  alt={t("Original")}
                  style={{ ...imgStyle, width: srcW * scale, height: srcH * scale, transformOrigin: "0 0", transform: viewTransform(shown, srcW, srcH, scale) }}
                  draggable={false}
                />
              </div>
            </div>
          </>
        )}
        {source && tool === "straighten" && !cropping && (
          <div className="pointer-events-none" style={boxStyle}>
            {[1, 2, 3, 4, 5].map((n) => (
              <div key={n}>
                <div className="absolute inset-x-0 h-px bg-text/35" style={{ top: `${(n * 100) / 6}%` }} />
                <div className="absolute inset-y-0 w-px bg-text/35" style={{ left: `${(n * 100) / 6}%` }} />
              </div>
            ))}
          </div>
        )}
        {source && cropping && (
          <div style={boxStyle}>
            <CropOverlay
              rect={cropRect}
              width={W}
              height={H}
              scale={scale}
              ratio={cropRatio}
              onChange={setCropRect}
              onDone={() => setCropping(null)}
              onCancel={cancelCrop}
            />
          </div>
        )}
        {source && hiding && (
          <div style={boxStyle}>
            <HideOverlay
              edit={edit}
              onEdit={onEdit}
              srcW={srcW}
              srcH={srcH}
              width={W}
              height={H}
              scale={scale}
              style={hideStyle}
              selected={area}
              onSelect={setArea}
              ready={result != null && encoded?.hideKey === hideKey}
              onDone={() => setTool(null)}
            />
          </div>
        )}
        {source && !cropping && (
          <>
            <div data-handle hidden={hiding} className="absolute inset-y-0 z-10 w-4 -translate-x-1/2 cursor-ew-resize" style={{ left: `${split * 100}%` }}>
              <div className="absolute inset-y-0 left-1/2 w-px -translate-x-1/2 bg-accent" />
              <div className="absolute top-1/2 left-1/2 flex h-7 w-7 -translate-x-1/2 -translate-y-1/2 items-center justify-center rounded-xs border border-accent bg-bg text-accent">
                <MoveHorizontal size={14} strokeWidth={1.5} />
              </div>
            </div>

            {!hiding && <span className="badge pointer-events-none absolute top-2 left-2 bg-bg">{t("Original")}</span>}
            <span className={`badge pointer-events-none absolute top-2 right-2 ${!result ? "bg-bg" : result.over_target ? "warn bg-bg" : "accent"}`}>
              {t("Encoded")}{result ? ` · ${result.codec}` : ""}
              {/* The quality picked to fit the target file size. */}
              {result?.quality != null && ` · q${result.quality}${result.over_target ? ` · ${t("over {n} KB", { n: settings.target_kb })}` : ""}`}
            </span>
            {error && (
              <span
                className="absolute bottom-2 left-1/2 z-10 flex max-w-[80%] -translate-x-1/2 cursor-default items-center gap-3 border border-err/50 bg-bg px-2 py-1 font-mono text-[11px] text-err"
                onPointerDown={(e) => e.stopPropagation()}
              >
                <span className="truncate" title={tm(error)}>
                  {tm(error)}
                </span>
                <span className="flex flex-none">
                  <CopyReport error={error} />
                </span>
              </span>
            )}
          </>
        )}
      </div>

      <div className="num grid flex-none grid-cols-2 border-t border-line text-[11.5px]">
        <div className="flex flex-wrap items-baseline gap-x-2 border-r border-line px-3 py-2 whitespace-nowrap">
          <span className="field-label mb-0">{t("Original")}</span>
          <span className="text-text">{formatBytes(source?.bytes)}</span>
          <span className="text-muted">{formatDims(source?.width, source?.height)}</span>
          {source && isEdited(moved) && <span className="text-accent">→ {formatDims(...editedDimensions(srcW, srcH, edit))}</span>}
        </div>
        <div className="flex flex-wrap items-baseline gap-x-2 px-3 py-2 whitespace-nowrap">
          <span className="field-label mb-0">{t("Encoded")}</span>
          {result ? (
            <>
              <span className="text-text">{formatBytes(result.bytes)}</span>
              <span className={grew ? "text-warn" : "text-ok"}>{formatDelta(result.input_bytes, result.bytes)}</span>
              <span className={resized ? "text-accent" : "text-muted"}>{formatDims(result.width, result.height)}</span>
              <span className="ml-auto text-muted">{formatMs(result.ms)}</span>
            </>
          ) : (
            <span className="text-dim">{encoding ? t("encoding…") : "—"}</span>
          )}
        </div>
      </div>
    </section>
  );
}

function Empty({ text, spinner, error }: { text: string; spinner?: boolean; error?: string }) {
  return (
    <div className={`flex h-full flex-col items-center justify-center gap-3 text-[12px] ${error ? "text-err" : "text-muted"}`}>
      {spinner ? <Loader2 size={20} strokeWidth={1.5} className="spin" /> : <ImageOff size={22} strokeWidth={1.5} />}
      <span className="max-w-[70%] text-center">{text}</span>
      {error && <span className="flex" onPointerDown={(e) => e.stopPropagation()}><CopyReport error={error} /></span>}
    </div>
  );
}
