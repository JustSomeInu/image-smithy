// Which images of the duplicate groups stay in the queue.

import type { DuplicateGroup } from "./types";

/** The user's own choices, by image id: true = keep. The rest follow the suggestion. */
export type Choices = ReadonlyMap<string, boolean>;

/** Without a choice, only the suggested (first) image of a group stays. */
export const isKept = (group: DuplicateGroup, id: string, choices: Choices) => choices.get(id) ?? group.images[0].id === id;

export function toggle(group: DuplicateGroup, id: string, choices: Choices): Choices {
  return new Map(choices).set(id, !isKept(group, id, choices));
}

export const keepAll = (group: DuplicateGroup, choices: Choices): Choices =>
  new Map([...choices, ...group.images.map((i) => [i.id, true] as const)]);

export function keepSuggested(group: DuplicateGroup, choices: Choices): Choices {
  const next = new Map(choices);
  group.images.forEach((i) => next.delete(i.id));
  return next;
}

/** The images to take out of the queue. */
export const takenOut = (groups: DuplicateGroup[], choices: Choices): Set<string> =>
  new Set(groups.flatMap((g) => g.images.filter((i) => !isKept(g, i.id, choices)).map((i) => i.id)));
