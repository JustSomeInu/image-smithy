import { useEffect, useState } from "react";

interface Props {
  value: number;
  onChange: (v: number) => void;
  min?: number;
  max?: number;
  placeholder?: string;
  label: string;
  suffix?: string;
  className?: string;
  disabled?: boolean;
}

/** Integer field that commits on blur / Enter and allows an empty draft. */
export function NumberInput({ value, onChange, min = 0, max = 65535, placeholder, label, suffix, className = "", disabled }: Props) {
  const [draft, setDraft] = useState(value ? String(value) : "");
  useEffect(() => setDraft(value ? String(value) : ""), [value]);
  const commit = () => {
    const n = Math.round(Number(draft));
    const v = draft.trim() === "" || !Number.isFinite(n) ? 0 : Math.min(max, Math.max(min, n));
    setDraft(v ? String(v) : "");
    if (v !== value) onChange(v);
  };
  return (
    <span className={`relative inline-flex items-center ${className}`}>
      <input
        className={suffix ? "input pr-7" : "input"}
        inputMode="numeric"
        aria-label={label}
        value={draft}
        placeholder={placeholder}
        disabled={disabled}
        onChange={(e) => setDraft(e.target.value.replace(/[^\d]/g, ""))}
        onBlur={commit}
        onKeyDown={(e) => e.key === "Enter" && (e.target as HTMLInputElement).blur()}
      />
      {suffix && <span className="num pointer-events-none absolute right-2 text-[11px] text-dim">{suffix}</span>}
    </span>
  );
}
