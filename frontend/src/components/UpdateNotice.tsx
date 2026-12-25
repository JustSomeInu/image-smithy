import { useEffect, useState } from "react";
import * as ipc from "../lib/ipc";
import { t } from "../lib/i18n";

/** A button that is only there when there is a newer version. */
export function UpdateNotice({ on }: { on: boolean }) {
  const [version, setVersion] = useState<string | null>(null);
  useEffect(() => {
    let current = true;
    setVersion(null);
    if (on)
      ipc.newerVersion().then(
        (v) => current && setVersion(v),
        () => {},
      );
    return () => {
      current = false;
    };
  }, [on]);
  if (!version) return null;
  return (
    <button type="button" className="badge cursor-pointer !border-accent !text-accent" onClick={() => void ipc.openDownloadPage()} title={t("Open the download page")}>
      {t("Version {version} is available", { version })}
    </button>
  );
}
