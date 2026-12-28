// Inclusive civil days, oldest first. Absent keys are gaps, including
// nutrients that no food that day reported. A recorded zero is a value.
export type TrendDay = { date: string; values: Record<string, number> };

export const HISTORY_DAYS = 3650;
export const HISTORY_PAGE_DAYS = 365;
