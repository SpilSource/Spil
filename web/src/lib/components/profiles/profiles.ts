import type { Profile } from '$lib/gen';

// Adding any descendant as a parent would introduce an inheritance cycle.
export function descendants(profiles: Profile[], root: string) {
  const children = new Map<string, string[]>();
  for (const profile of profiles) {
    for (const parent of profile.extends ?? []) {
      const ids = children.get(parent) ?? [];
      ids.push(profile.id);
      children.set(parent, ids);
    }
  }
  const found = new Set([root]);
  for (const id of found) {
    for (const child of children.get(id) ?? []) found.add(child);
  }
  return found;
}

// Match the hub's ASCII case-insensitive lookup, including canonical names.
export function aliasConflict(others: [string, string[]][], spellings: string[]) {
  const fold = (text: string) => text.replace(/[A-Z]/g, (letter) => letter.toLowerCase());
  const seen = new Set(others.flatMap(([key, aliases]) => [key, ...aliases]).map(fold));
  for (const spelling of spellings) {
    if (seen.has(fold(spelling))) return spelling;
    seen.add(fold(spelling));
  }
  return undefined;
}
