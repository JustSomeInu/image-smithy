import type { AppConfig, Edit, EncodeSettings, QueueItem, WatchStatus } from "../../lib/types";
import type { EditTargets } from "./EditBar";
import { SplitViewer } from "./SplitViewer";
import { AdjustPanel, EncoderPanel, MetadataPanel, NamingPanel, OutputPanel, ResizePanel, WatchPanel, WatermarkPanel, WhenDonePanel, LanguagePanel } from "./Panels";
import type { Language } from "../../lib/i18n";

export interface AdvancedViewProps {
  item: QueueItem | null;
  config: AppConfig;
  onSettings: (s: EncodeSettings) => void;
  onConfig: (patch: Partial<AppConfig>) => void;
  /** Steps with the same `drag` in a row are undone together. */
  onEdit: (e: Edit, drag?: string) => void;
  targets: EditTargets;
  gpsCount: number;
  watchStatus: WatchStatus | null;
  language: Language;
  onLanguage: (l: Language) => void;
  disabled: boolean;
  index: number;
  total: number;
}

/** Split viewer in the middle, numbered parameter panels on the right. */
export function AdvancedView({ item, config, onSettings, onConfig, onEdit, targets, gpsCount, watchStatus, language, onLanguage, disabled, index, total }: AdvancedViewProps) {
  const props = { settings: config.settings, onChange: onSettings, disabled };
  return (
    <>
      <SplitViewer item={item} settings={config.settings} onEdit={onEdit} targets={targets} disabled={disabled} />
      <aside className="sections flex w-[360px] flex-none max-[1200px]:w-[312px] flex-col gap-3 overflow-y-auto pr-0.5">
        <OutputPanel {...props} />
        <EncoderPanel {...props} />
        <ResizePanel {...props} item={item} />
        <AdjustPanel {...props} item={item} onEdit={onEdit} />
        <WatermarkPanel {...props} />
        <MetadataPanel {...props} item={item} gpsCount={gpsCount} />
        <NamingPanel config={config} onConfig={onConfig} disabled={disabled} item={item} index={index} total={total} />
        <WatchPanel config={config} onConfig={onConfig} status={watchStatus} />
        <WhenDonePanel config={config} onConfig={onConfig} />
        <LanguagePanel language={language} onLanguage={onLanguage} config={config} onConfig={onConfig} />
      </aside>
    </>
  );
}
