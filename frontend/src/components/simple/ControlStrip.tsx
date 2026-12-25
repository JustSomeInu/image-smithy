import type { EncodeSettings } from "../../lib/types";
import { Chip } from "../ui/Chip";
import { hasSliders } from "../../lib/settings";
import { AutoImprove, FormatControl, MaxSizeControl, PrivacyControl, QualityControl } from "../controls";
import { t } from "../../lib/i18n";

interface Props {
  settings: EncodeSettings;
  onChange: (s: EncodeSettings) => void;
  gpsCount: number;
  disabled: boolean;
}

function Group({ label, note, children, className = "" }: { label: string; note?: string; children: React.ReactNode; className?: string }) {
  return (
    <div className={`flex min-w-0 flex-col ${className}`}>
      <span className="field-label">
        <span className="idx mr-2 tracking-normal" />
        {label}
        {note && <span className="dim">{note}</span>}
      </span>
      {children}
    </div>
  );
}

/** Simple Mode's streamlined strip: Format · Quality · Max Size · Privacy & Look. */
export function ControlStrip({ settings, onChange, gpsCount, disabled }: Props) {
  const props = { settings, onChange, disabled };
  const w = settings.watermark;
  return (
    <section className="panel sections grid flex-none grid-cols-[minmax(280px,1.1fr)_minmax(300px,1.2fr)] gap-x-6 gap-y-4 p-4 2xl:grid-cols-[minmax(300px,1fr)_minmax(320px,1.1fr)_auto_auto]">
      <Group label={t("Format")}>
        <FormatControl {...props} />
      </Group>
      <Group label={t("Quality")} note={settings.format === "png" ? t("PNG is lossless") : undefined}>
        <QualityControl {...props} />
      </Group>
      <Group label={t("Max Size")} note={t("longest edge, never enlarged")}>
        <MaxSizeControl {...props} />
      </Group>
      <Group label={t("Privacy & Look")}>
        <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
          <PrivacyControl {...props} gpsCount={gpsCount} />
          <AutoImprove value={settings.adjust} disabled={disabled} onChange={(patch) => onChange({ ...settings, adjust: { ...settings.adjust, ...patch } })} />
          {hasSliders(settings.adjust) && (
            <span className="badge" title={t("Set in Advanced → Adjust")}>
              {t("Colors adjusted")}
            </span>
          )}
          {(w.enabled || w.text || w.logo_path) && (
            <Chip
              checked={w.enabled}
              disabled={disabled}
              onChange={(enabled) => onChange({ ...settings, watermark: { ...w, enabled } })}
              title={`${w.kind === "text" ? `“${w.text}”` : w.logo_path} · ${t("set up in Advanced → Watermark")}`}
            >
              {t("Watermark")}
            </Chip>
          )}
        </div>
      </Group>
    </section>
  );
}
