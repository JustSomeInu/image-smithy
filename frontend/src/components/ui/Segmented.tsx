import type { ReactNode } from "react";

export interface SegmentOption<T> {
  value: T;
  label: ReactNode;
  note?: ReactNode;
  title?: string;
  disabled?: boolean;
}

interface Props<T> {
  value: T | null;
  options: SegmentOption<T>[];
  onChange: (value: T) => void;
  label: string;
  full?: boolean;
  disabled?: boolean;
}

/** Radio-group segmented control (ytdlp-gui style: checked segment inverts). */
export function Segmented<T extends string | number>({ value, options, onChange, label, full, disabled }: Props<T>) {
  return (
    <div className={`segmented${full ? " full" : ""}`} role="radiogroup" aria-label={label}>
      {options.map((o) => (
        <button
          key={String(o.value)}
          type="button"
          role="radio"
          title={o.title}
          aria-checked={value === o.value}
          disabled={disabled || o.disabled}
          onClick={() => onChange(o.value)}
        >
          {o.label}
          {o.note != null && <span className="note">{o.note}</span>}
        </button>
      ))}
    </div>
  );
}
