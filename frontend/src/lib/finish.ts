// What happens when a batch ends: a sound, the folder, sleep. All off by default.

import type { WhenDone } from "./types";

export type Outcome = "done" | "failed" | "cancelled";

export const SLEEP_SECONDS = 30;

export const NOTHING: WhenDone = { sound: false, openFolder: false, sleep: false };

/** How a batch ended. One failed or cancelled image counts for the whole batch. */
export const outcomeOf = (s: { failed: number; cancelled: number }): Outcome => (s.failed ? "failed" : s.cancelled ? "cancelled" : "done");

/** What to do once a batch has ended. A failure still makes the sound, as it needs a look. */
export function onFinish(want: WhenDone, outcome: Outcome): WhenDone {
  return { sound: want.sound && outcome !== "cancelled", openFolder: want.openFolder && outcome === "done", sleep: want.sleep && outcome === "done" };
}

/** Whether the countdown may go on (or end in sleep): only while nothing new has been started. */
export const maySleep = (work: { atEnd: number; now: number; busy: boolean }) => !work.busy && work.now === work.atEnd;

/** Two short tones, made on the spot. */
export function playDone(): void {
  try {
    const audio = new AudioContext();
    const gain = audio.createGain();
    gain.connect(audio.destination);
    gain.gain.value = 0;
    for (const [at, pitch] of [[0, 660], [0.16, 880]]) {
      const tone = audio.createOscillator();
      tone.frequency.value = pitch;
      tone.connect(gain);
      const start = audio.currentTime + at;
      gain.gain.setValueAtTime(0, start);
      gain.gain.linearRampToValueAtTime(0.18, start + 0.01);
      gain.gain.exponentialRampToValueAtTime(0.001, start + 0.14);
      tone.start(start);
      tone.stop(start + 0.15);
      if (at) tone.onended = () => void audio.close();
    }
  } catch {
    // No sound output.
  }
}
