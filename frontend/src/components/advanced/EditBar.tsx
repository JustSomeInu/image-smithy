import { ArrowLeftRight, CaretsToAxisDashedHorizontal, CaretsToAxisDashedVertical, CopyCheck, Crop as CropIcon, DraftingCompass, EyeOff, Loader2, RotateCcw, RotateCw, ScanText, Undo2, X } from "lucide-react";
import type { Edit, HideStyle } from "../../lib/types";
import { RATIOS, MAX_STRAIGHTEN, describeEdit, isEdited, mirror, straightenTo, turn, viewAngle, type CopyParts, type RatioKey, type Rect } from "../../lib/edit";
import { formatNumber } from "../../lib/format";
import { modHint } from "../../lib/shortcuts";
import { Chip } from "../ui/Chip";
import { NumberInput } from "../ui/NumberInput";
import { Slider } from "../ui/Slider";
import { Segmented } from "../ui/Segmented";
import { msg, t } from "../../lib/i18n";

export type CopyScope = "selected" | "all";

/** Edit actions that reach beyond the image being shown. */
export interface EditTargets {
  /** Other images selected in the queue / other images in the queue. */
  selected: number;
  all: number;
  /** Edited images in the whole queue. */
  edited: number;
  onCopy: (parts: CopyParts, scope: CopyScope) => void;
  onResetAll: () => void;
  /** Copy the text in the image being shown. */
  onCopyText: () => void;
  reading: boolean;
  canUndo: boolean;
  onUndo: () => void;
}

interface Props {
  edit: Edit;
  onEdit: (e: Edit, drag?: string) => void;
  /** Upright size of the source image. */
  width: number;
  height: number;
  disabled: boolean;
  targets: EditTargets;
  crop: CropTools | null;
  onStartCrop: () => void;
  /** Which parts the open copy row copies; `null` while it is closed. */
  parts: CopyParts | null;
  onParts: (parts: CopyParts | null) => void;
  /** The tool whose row is open. */
  tool: EditTool | null;
  onTool: (tool: EditTool | null) => void;
  hide: HideTools;
}

export type EditTool = "straighten" | "hide";

export interface HideTools {
  /** Of the selected box, or for new ones. */
  style: HideStyle;
  onStyle: (style: HideStyle) => void;
  onRemoveAll: () => void;
}

export interface CropTools {
  rect: Rect;
  ratioKey: RatioKey;
  tall: boolean;
  onRatio: (key: RatioKey, tall: boolean) => void;
  onSide: (side: "w" | "h", px: number) => void;
  onCancel: () => void;
  onDone: () => void;
}

const HIDE_STYLES: { value: HideStyle; label: string; title: string }[] = [
  { value: "pixelate", label: msg("Pixelate"), title: msg("A few coarse squares") },
  { value: "blur", label: msg("Blur"), title: msg("Soft, and as coarse as the squares") },
  { value: "black", label: msg("Black"), title: msg("Nothing is left to see") },
];

const ICON = { size: 14, strokeWidth: 1.5 } as const;

/** Crop, rotate and mirror tools above the preview. */
export function EditBar({ edit, onEdit, width, height, disabled, targets, crop, onStartCrop, parts, onParts, tool, onTool, hide }: Props) {
  const edited = isEdited(edit);
  const angle = viewAngle(edit);
  const any = parts != null && (parts.crop || parts.rotation || parts.adjust || (parts.hide && !!edit.hide?.length));

  if (crop) {
    return (
      <div className="flex flex-none flex-wrap items-center gap-1.5 border-b border-line px-3 py-1.5">
        <Segmented<RatioKey>
          label={t("Crop ratio")}
          value={crop.ratioKey}
          options={RATIOS.map((r) => ({ value: r.key, label: t(r.label), title: r.key === "original" ? t("The image's own ratio") : undefined }))}
          onChange={(key) => crop.onRatio(key, crop.tall)}
        />
        <button
          className="btn icon"
          title={t("Turn the ratio on its side (16:9 ↔ 9:16)")}
          aria-label={t("Turn the ratio on its side")}
          aria-pressed={crop.tall}
          disabled={crop.ratioKey === "free" || crop.ratioKey === "1:1"}
          onClick={() => crop.onRatio(crop.ratioKey, !crop.tall)}
        >
          <ArrowLeftRight {...ICON} className={crop.tall ? "rotate-90 text-accent" : ""} />
        </button>
        <span className="flex items-center gap-1.5">
          <NumberInput label={t("Crop width")} className="w-[60px]" min={1} value={crop.rect.w} onChange={(px) => crop.onSide("w", px)} />
          <span className="text-dim">×</span>
          <NumberInput label={t("Crop height")} className="w-[60px]" min={1} value={crop.rect.h} onChange={(px) => crop.onSide("h", px)} />
        </span>
        <span className="ml-auto flex gap-1.5">
          <button className="btn" onClick={crop.onCancel} title={t("Escape")}>
            {t("Cancel")}
          </button>
          <button className="btn primary" onClick={crop.onDone} title={t("Enter")}>
            {t("Done")}
          </button>
        </span>
      </div>
    );
  }

  return (
    <div className="flex-none border-b border-line px-2 py-1.5">
      <div className="flex flex-wrap items-center gap-1">
        <button className="btn px-2" disabled={disabled} onClick={onStartCrop} title={t("Crop this image")}>
          <CropIcon {...ICON} /> {t("Crop")}
        </button>
        <button
          className="btn icon"
          disabled={disabled}
          title={t("Rotate 90° left")}
          aria-label={t("Rotate 90° left")}
          onClick={() => onEdit(turn(edit, false))}
        >
          <RotateCcw {...ICON} />
        </button>
        <button
          className="btn icon"
          disabled={disabled}
          title={t("Rotate 90° right")}
          aria-label={t("Rotate 90° right")}
          onClick={() => onEdit(turn(edit, true))}
        >
          <RotateCw {...ICON} />
        </button>
        <button className="btn icon" disabled={disabled} title={t("Flip left to right")} aria-label={t("Flip left to right")} onClick={() => onEdit(mirror(edit, false))}>
          <CaretsToAxisDashedVertical {...ICON} />
        </button>
        <button className="btn icon" disabled={disabled} title={t("Flip top to bottom")} aria-label={t("Flip top to bottom")} onClick={() => onEdit(mirror(edit, true))}>
          <CaretsToAxisDashedHorizontal {...ICON} />
        </button>
        <button className="btn icon" disabled={disabled} aria-expanded={tool === "straighten"} title={t("Straighten")} aria-label={t("Straighten")} onClick={() => onTool(tool === "straighten" ? null : "straighten")}>
          <DraftingCompass {...ICON} className={tool === "straighten" || edit.straighten ? "text-accent" : ""} />
        </button>
        <button className="btn px-2" disabled={disabled} aria-expanded={tool === "hide"} title={t("Hide faces, number plates or text")} aria-label={t("Hide faces, number plates or text")} onClick={() => onTool(tool === "hide" ? null : "hide")}>
          <EyeOff {...ICON} className={tool === "hide" || edit.hide ? "text-accent" : ""} /> <span className="max-[1439px]:hidden">{t("Hide")}</span>
        </button>
        <button className="btn px-2" disabled={disabled || targets.reading} title={t("Copy the words in this picture")} aria-label={t("Copy text")} onClick={targets.onCopyText}>
          {targets.reading ? <Loader2 {...ICON} className="spin" /> : <ScanText {...ICON} />} <span className="max-[1439px]:hidden">{t("Copy text")}</span>
        </button>
        <span className="ml-auto flex items-center gap-1">
          <button className="btn icon ghost" disabled={disabled || !targets.canUndo} onClick={targets.onUndo} title={`${t("Undo the last edit")} (${modHint("Z")})`} aria-label={t("Undo the last edit")}>
            <Undo2 {...ICON} />
          </button>
          <button
            className="btn icon ghost"
            disabled={disabled || targets.all === 0}
            aria-expanded={parts != null}
            aria-label={t("Copy edits to other images")}
            title={t("Copy this crop, rotation or colors to other images")}
            onClick={() => onParts(parts ? null : { crop: true, rotation: true, adjust: edit.adjust != null })}
          >
            <CopyCheck {...ICON} className={parts ? "text-accent" : ""} />
          </button>
          <button className="btn ghost px-2" disabled={disabled || !edited} onClick={() => onEdit({ crop: null, rotate: 0, flip: false })} title={edited ? describeEdit(edit, width, height) : t("No edits on this image")}>
            {t("Reset")}
          </button>
        </span>
      </div>

      {tool === "hide" && (
        <div className="mt-1.5 flex flex-wrap items-center gap-1.5 border-t border-line pt-1.5">
          <Segmented<HideStyle> label={t("How to hide")} value={hide.style} disabled={disabled} options={HIDE_STYLES.map((s) => ({ value: s.value, label: t(s.label), title: t(s.title) }))} onChange={hide.onStyle} />
          <span className="order-last basis-full text-[11px] text-muted">
            {edit.hide?.length ? t("Black is the safest for text and number plates.") : t("Draw a box over what nobody should see.")}
          </span>
          <button className="btn ghost ml-auto px-2" disabled={disabled || !edit.hide?.length} onClick={hide.onRemoveAll}>
            {t("Remove all")} <span className="num opacity-70 max-[1200px]:hidden">{edit.hide?.length ?? 0}</span>
          </button>
          <button className="btn primary px-2 max-[1100px]:hidden" onClick={() => onTool(null)}>
            {t("Done")}
          </button>
        </div>
      )}

      {tool === "straighten" && (
        <div className="mt-1.5 flex items-center gap-2 border-t border-line pt-1.5">
          <span className="field-label mb-0 whitespace-nowrap">{t("Straighten")}</span>
          <Slider label={t("Straighten")} min={-MAX_STRAIGHTEN} max={MAX_STRAIGHTEN} step={0.1} value={angle} disabled={disabled} onChange={(v) => onEdit(straightenTo(edit, v), "straighten")} />
          <span className="num w-12 flex-none text-right text-[11.5px]">{angle > 0 ? "+" : ""}{formatNumber(angle, 1)}°</span>
          <button className="btn icon ghost" disabled={disabled || !angle} title={t("Do not straighten")} aria-label={t("Do not straighten")} onClick={() => onEdit(straightenTo(edit, 0))}>
            <X {...ICON} />
          </button>
        </div>
      )}

      {parts && targets.all > 0 && (
        <div className="mt-1.5 flex flex-wrap items-center gap-1 border-t border-line pt-1.5">
          <span className="field-label mr-1 mb-0">{t("Copy")}</span>
          <Chip
            checked={parts.crop}
            disabled={disabled}
            onChange={(v) => onParts({ ...parts, crop: v })}
            title={t("Images of the same shape get the same area; others the largest area with the same ratio")}
          >
            {t("Crop")}
          </Chip>
          <Chip checked={parts.rotation} disabled={disabled} onChange={(v) => onParts({ ...parts, rotation: v })} title={t("Rotation, flips and straightening")}>
            {t("Rotation")}
          </Chip>
          <Chip checked={parts.adjust} disabled={disabled} onChange={(v) => onParts({ ...parts, adjust: v })} title={t("This image's own brightness, colors and sharpness")}>
            {t("Colors")}
          </Chip>
          {edit.hide && (
            <Chip checked={!!parts.hide} disabled={disabled} onChange={(v) => onParts({ ...parts, hide: v })} title={t("The same places on the other images. Look at each of them: faces may be elsewhere there")}>
              {t("Hidden areas")}
            </Chip>
          )}
          <button
            className="btn px-2"
            disabled={disabled || targets.selected === 0 || !any}
            onClick={() => targets.onCopy(parts, "selected")}
            title={targets.selected ? t("Copy to the selected images") : t("{key} or Shift+click rows in the queue to select more images", { key: modHint(t("click")) })}
          >
            {t("Selected")} <span className="num opacity-70">{targets.selected}</span>
          </button>
          <button className="btn px-2" disabled={disabled || !any} onClick={() => targets.onCopy(parts, "all")} title={t("Copy to every other image")}>
            {t("All")} <span className="num opacity-70">{targets.all}</span>
          </button>
          <button className="btn ghost ml-auto px-2" disabled={disabled || targets.edited === 0} onClick={targets.onResetAll} title={t("Remove the edits from every image in the queue")}>
            {t("Reset all")} <span className="num opacity-70">{targets.edited}</span>
          </button>
        </div>
      )}
    </div>
  );
}
