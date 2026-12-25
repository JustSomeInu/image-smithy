import { useEffect, useRef, useState } from "react";
import { dragCrop, type Handle, type Rect } from "../../lib/edit";

interface Props {
  /** The crop in image pixels, as shown. */
  rect: Rect;
  /** Full size of the shown image, in pixels. */
  width: number;
  height: number;
  /** Screen pixels per image pixel. */
  scale: number;
  ratio: number | null;
  onChange: (rect: Rect) => void;
  onDone: () => void;
  onCancel: () => void;
}

const CORNERS: Handle[] = ["nw", "ne", "sw", "se"];
const EDGES: Handle[] = ["n", "s", "e", "w"];
const NUDGE: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };

const cursor = (h: Handle) =>
  h === "move" ? "move" : h === "n" || h === "s" ? "ns-resize" : h === "e" || h === "w" ? "ew-resize" : h === "nw" || h === "se" ? "nwse-resize" : "nesw-resize";

/** Draggable crop area over the whole image; what is cut away is dimmed. */
export function CropOverlay({ rect, width, height, scale, ratio, onChange, onDone, onCancel }: Props) {
  const [dragged, setDragged] = useState<Rect | null>(null);
  const drag = useRef<{ handle: Handle; x: number; y: number; from: Rect } | null>(null);
  const r = dragged ?? rect;

  // Arrow keys nudge the area, Enter keeps it, Escape drops the changes. Captured,
  // so the queue's own arrow and Delete keys rest while cropping.
  const keys = useRef<(e: KeyboardEvent) => void>(() => {});
  keys.current = (e) => {
    const target = e.target as HTMLElement;
    if (target.tagName === "INPUT" || e.metaKey || e.ctrlKey || e.altKey) return;
    if (e.key === "Escape") onCancel();
    else if (e.key === "Enter" && target.tagName !== "BUTTON") onDone();
    else if (e.key in NUDGE) {
      const step = e.shiftKey ? 10 : 1;
      onChange(dragCrop(rect, "move", NUDGE[e.key][0] * step, NUDGE[e.key][1] * step, null, width, height));
    } else if (e.key !== "Delete" && e.key !== "Backspace") return;
    e.preventDefault();
    e.stopImmediatePropagation();
  };
  useEffect(() => {
    const on = (e: KeyboardEvent) => keys.current(e);
    window.addEventListener("keydown", on, true);
    return () => window.removeEventListener("keydown", on, true);
  }, []);

  const down = (e: React.PointerEvent) => {
    const handle = (e.target as HTMLElement).dataset.crop as Handle | undefined;
    if (e.button !== 0 || !handle) return;
    e.stopPropagation();
    drag.current = { handle, x: e.clientX, y: e.clientY, from: rect };
    e.currentTarget.setPointerCapture(e.pointerId);
  };
  const move = (e: React.PointerEvent) => {
    const d = drag.current;
    if (d) setDragged(dragCrop(d.from, d.handle, (e.clientX - d.x) / scale, (e.clientY - d.y) / scale, ratio, width, height));
  };
  const up = () => {
    drag.current = null;
    if (dragged) onChange(dragged);
    setDragged(null);
  };

  const [x, y, w, h] = [r.x * scale, r.y * scale, r.w * scale, r.h * scale];
  const shade = "pointer-events-none absolute bg-bg/75";
  const line = "pointer-events-none absolute bg-text/35";
  const place = (handle: Handle): React.CSSProperties => ({
    left: handle.includes("w") ? 0 : handle.includes("e") ? "100%" : "50%",
    top: handle.includes("n") ? 0 : handle.includes("s") ? "100%" : "50%",
    cursor: cursor(handle),
  });

  return (
    <div className="absolute inset-0" onPointerDown={down} onPointerMove={move} onPointerUp={up} onPointerCancel={up} style={{ touchAction: "none" }}>
      <div className={shade} style={{ left: 0, right: 0, top: 0, height: y }} />
      <div className={shade} style={{ left: 0, right: 0, top: y + h, bottom: 0 }} />
      <div className={shade} style={{ left: 0, width: x, top: y, height: h }} />
      <div className={shade} style={{ left: x + w, right: 0, top: y, height: h }} />

      <div data-crop="move" className="absolute border border-accent" style={{ left: x, top: y, width: w, height: h, cursor: "move" }}>
        {[1, 2].map((n) => (
          <div key={n}>
            <div className={line} style={{ left: `${(n * 100) / 3}%`, top: 0, bottom: 0, width: 1 }} />
            <div className={line} style={{ top: `${(n * 100) / 3}%`, left: 0, right: 0, height: 1 }} />
          </div>
        ))}
        {EDGES.map((e) => (
          <div
            key={e}
            data-crop={e}
            className={`absolute -translate-x-1/2 -translate-y-1/2 ${e === "n" || e === "s" ? "h-3 w-full" : "h-full w-3"}`}
            style={place(e)}
          />
        ))}
        {CORNERS.map((c) => (
          <div key={c} data-crop={c} className="absolute h-5 w-5 -translate-x-1/2 -translate-y-1/2" style={place(c)}>
            <div className="pointer-events-none absolute inset-[5px] rounded-[2px] border border-accent bg-bg" />
          </div>
        ))}
      </div>
      <span
        className="num pointer-events-none absolute border border-line-strong bg-bg px-1.5 text-[11px] text-text"
        style={{ left: x + 6, top: y + 6, display: w > 90 && h > 34 ? undefined : "none" }}
      >
        {r.w}×{r.h}
      </span>
    </div>
  );
}
