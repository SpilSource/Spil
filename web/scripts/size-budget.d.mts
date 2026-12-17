export const BUDGET_BYTES: number;
export function summarize(entries: { file: string; bytes: number }[]): {
    total: number;
    ok: boolean;
};
