interface Props {
  value: number;
  min: number;
  max: number;
  step?: number;
  onChange: (v: number) => void;
  label: string;
  disabled?: boolean;
}

/** Range input with the filled-track look; the fill is driven by `--fill`. */
export function Slider({ value, min, max, step = 1, onChange, label, disabled }: Props) {
  const fill = `${((value - min) / (max - min)) * 100}%`;
  return (
    <input
      type="range"
      className="range"
      aria-label={label}
      min={min}
      max={max}
      step={step}
      value={value}
      disabled={disabled}
      style={{ ["--fill" as string]: fill }}
      onChange={(e) => onChange(Number(e.target.value))}
    />
  );
}
