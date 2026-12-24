// Status vocabulary for docs/features/map.ts — the four words the legacy
// feature-map table used. `todo` (not built yet) and `gap` (decided not to build /
// known missing) stay distinct on purpose.
export const STATUSES = ["done", "partial", "todo", "gap"] as const;
export const LABELS = {
  done: "已实现",
  partial: "部分实现",
  todo: "未实现",
  gap: "缺失",
} as const;
export const REPO = ".";
export type Status = (typeof STATUSES)[number];
