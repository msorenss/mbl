import type { components } from "../api/schema";

export type SortField = components["schemas"]["SortField"];
export type SortOrder = components["schemas"]["SortOrder"];
export interface LibrarySort {
  field: SortField;
  order: SortOrder;
}

/** Typed, so a name the server does not know is not accepted here. */
export const SORT_FIELDS: readonly (readonly [SortField, string])[] = [
  ["title", "Title"],
  ["added", "Date added"],
  ["year", "Release year"],
  ["rating", "Rating"],
  ["myrating", "My rating"],
];

export const DEFAULT_SORT: LibrarySort = { field: "title", order: "asc" };

/** Picking a field: titles from A, everything else newest or best first. */
export function sortBy(field: SortField): LibrarySort {
  return { field, order: field === "title" ? "asc" : "desc" };
}

/** What the server or an earlier version of the web stored, without anything unknown. */
export function readLibrarySort(value: unknown): Record<string, LibrarySort> {
  const out: Record<string, LibrarySort> = {};
  if (!value || typeof value !== "object" || Array.isArray(value)) return out;
  for (const [id, sort] of Object.entries(value as Record<string, Partial<LibrarySort> | null>)) {
    const known = SORT_FIELDS.some(([field]) => field === sort?.field);
    if (known && (sort?.order === "asc" || sort?.order === "desc"))
      out[id] = { field: sort.field as SortField, order: sort.order };
  }
  return out;
}
