import { useEffect, useRef, useState } from "react";
import { X } from "lucide-react";
import type { Edit, HiddenArea, HideStyle } from "../../lib/types";
import { areaFromView, areaToView, dragArea, drawnArea, type ShownArea } from "../../lib/edit";
import { t } from "../../lib/i18n";

interface Props {
  edit: Edit;
  onEdit: (e: Edit, drag?: string) => void;
  /** Upright size of the source, size of what is shown of it, and screen pixels per image pixel. */
  srcW: number;
  srcH: number;
  width: number;
  height: number;
  scale: number;
  /** For newly drawn boxes. */
  style: HideStyle;
  selected: number | null;
  onSelect: (index: number | null) => void;
  /** Whether the picture underneath already has these boxes hidden. */
  ready: boolean;
  onDone: () => void;
}

const CORNERS: [number, number][] = [[-1, -1], [1, -1], [-1, 1], [1, 1]];

type Drag = { x: number; y: number } & ({ kind: "draw"; from: [number, number] } | { kind: "change"; index: number; corner: [number, number] | null; from: ShownArea });

/** Draws, moves and resizes the boxes that hide parts of the image. */
export function HideOverlay({ edit, onEdit, srcW, srcH, width, height, scale, style, selected, onSelect, ready, onDone }: Props) {
  const areas = edit.hide ?? [];
  const box = useRef<HTMLDivElement>(null);
  const drag = useRef<Drag | null>(null);
  /** The box being drawn (index -1) or changed. */
  const [live, setLive] = useState<{ index: number; area: ShownArea } | null>(null);

  const put = (list: HiddenArea[]) => {
    const { hide: _, ...rest } = edit;
    onEdit(list.length ? { ...rest, hide: list } : rest);
  };
  const remove = (index: number) => {
    onSelect(null);
    put(areas.filter((_, i) => i !== index));
  };

  // Delete takes the box off, not the image out of the queue.
  const keys = useRef<(e: KeyboardEvent) => void>(() => {});
  keys.current = (e) => {
    if ((e.target as HTMLElement).tagName === "INPUT" || e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === "Escape") selected != null ? onSelect(null) : onDone();
    else if ((e.key === "Delete" || e.key === "Backspace") && selected != null) remove(selected);
    else if (e.key !== "Delete" && e.key !== "Backspace") return;
    e.preventDefault();
    e.stopImmediatePropagation();
  };
  useEffect(() => {
    const on = (e: KeyboardEvent) => keys.current(e);
    window.addEventListener("keydown", on, true);
    return () => window.removeEventListener("keydown", on, true);
  }, []);

  const down = (e: React.PointerEvent) => {
    const target = e.target as HTMLElement;
    if (e.button !== 0 || target.closest("button")) return;
    e.stopPropagation();
    const index = target.dataset.area ? Number(target.dataset.area) : null;
    onSelect(index);
    const at = { x: e.clientX, y: e.clientY };
    if (index != null) {
      const corner = target.dataset.corner ? CORNERS[Number(target.dataset.corner)] : null;
      drag.current = { ...at, kind: "change", index, corner, from: areaToView(areas[index], srcW, srcH, edit) };
    } else {
      const r = box.current!.getBoundingClientRect();
      drag.current = { ...at, kind: "draw", from: [(e.clientX - r.left) / scale, (e.clientY - r.top) / scale] };
    }
    e.currentTarget.setPointerCapture(e.pointerId);
  };
  const move = (e: React.PointerEvent) => {
    const d = drag.current;
    if (!d) return;
    const [dx, dy] = [(e.clientX - d.x) / scale, (e.clientY - d.y) / scale];
    if (d.kind === "draw") {
      const area = drawnArea(d.from, [d.from[0] + dx, d.from[1] + dy], width, height, 5 / scale);
      setLive(area && { index: -1, area });
    } else if (dx || dy) setLive({ index: d.index, area: dragArea(d.from, d.corner, dx, dy, width, height) });
  };
  const up = () => {
    drag.current = null;
    if (!live) return;
    const stored = areaFromView(live.area, srcW, srcH, edit);
    if (live.index < 0) {
      put([...areas, { ...stored, style }]);
      onSelect(areas.length);
    } else put(areas.map((a, i) => (i === live.index ? { ...stored, style: a.style } : a)));
    setLive(null);
  };

  const shown = areas.map((a, i) => ({ index: i, style: a.style, area: live?.index === i ? live.area : areaToView(a, srcW, srcH, edit) }));
  if (live?.index === -1) shown.push({ index: -1, style, area: live.area });

  return (
    <div ref={box} className="absolute inset-0 cursor-crosshair overflow-hidden" onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={up} style={{ touchAction: "none" }}>
      {shown.map(({ index, style: how, area: a }) => {
        const on = index === selected;
        // Until the picture is ready, and while a box moves, it is covered here.
        const cover = !ready || live?.index === index;
        return (
          <div
            key={index}
            data-area={index}
            className={`absolute border ${on ? "border-accent" : "border-text/60"}`}
            style={{
              left: (a.x - a.w / 2) * scale,
              top: (a.y - a.h / 2) * scale,
              width: a.w * scale,
              height: a.h * scale,
              transform: a.angle ? `rotate(${a.angle}deg)` : undefined,
              background: how === "black" ? "#000" : cover ? "rgb(60 66 76 / 0.92)" : undefined,
              cursor: "move",
            }}
          >
            {on && (
              <>
                {CORNERS.map(([sx, sy], c) => (
                  <div
                    key={c}
                    data-area={index}
                    data-corner={c}
                    className="absolute h-5 w-5 -translate-x-1/2 -translate-y-1/2"
                    style={{ left: sx < 0 ? 0 : "100%", top: sy < 0 ? 0 : "100%", cursor: sx === sy ? "nwse-resize" : "nesw-resize" }}
                  >
                    <div className="pointer-events-none absolute inset-[5px] rounded-[2px] border border-accent bg-bg" />
                  </div>
                ))}
                <button
                  className="absolute top-1/2 left-full ml-2 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded-xs border border-line-strong bg-bg text-text hover:border-err hover:text-err"
                  title={t("Remove this box")}
                  aria-label={t("Remove this box")}
                  onClick={() => remove(index)}
                >
                  <X size={13} strokeWidth={1.5} />
                </button>
              </>
            )}
          </div>
        );
      })}
    </div>
  );
}
