import { useSyncExternalStore } from "react";

// Matches the `max-[1200px]:` (below 1200px) classes and the media query in styles.css.
const query = () => window.matchMedia("(max-width: 1199px)");
const subscribe = (cb: () => void) => {
  const m = query();
  m.addEventListener("change", cb);
  return () => m.removeEventListener("change", cb);
};

/** Whether the window is too narrow for Advanced mode's full-width side columns. */
export const useNarrow = () => useSyncExternalStore(subscribe, () => query().matches);
