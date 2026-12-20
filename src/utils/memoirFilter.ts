export type TimeHorizon = "30days" | "month" | "quarter" | "all";

export interface DatedVaultFile {
  name: string;
  updated_at: string;
}

/**
 * Extracts a local calendar Date from standard vault filenames
 * (`daily_YYYY-MM-DD`, `weekly_YYYY-Www`, `monthly_YYYY-MM`, `YYYYMMDD_...`)
 * or falls back to `updated_at`.
 */
export function extractVaultFileDate(file: DatedVaultFile): Date | null {
  const stem = file.name.replace(/\.md$/, "");

  const dailyMatch = stem.match(/^daily_(\d{4})-(\d{2})-(\d{2})/);
  if (dailyMatch) {
    return new Date(Number(dailyMatch[1]), Number(dailyMatch[2]) - 1, Number(dailyMatch[3]));
  }

  const monthlyMatch = stem.match(/^monthly_(\d{4})-(\d{2})/);
  if (monthlyMatch) {
    return new Date(Number(monthlyMatch[1]), Number(monthlyMatch[2]) - 1, 15);
  }

  const weeklyMatch = stem.match(/^weekly_(\d{4})-W(\d{2})/);
  if (weeklyMatch) {
    const year = Number(weeklyMatch[1]);
    const week = Number(weeklyMatch[2]);
    const jan4 = new Date(year, 0, 4);
    const dayOffset = (week - 1) * 7 + (4 - (jan4.getDay() || 7));
    return new Date(year, 0, 4 + dayOffset);
  }

  const compactMatch = stem.match(/^(\d{4})(\d{2})(\d{2})_/);
  if (compactMatch) {
    return new Date(Number(compactMatch[1]), Number(compactMatch[2]) - 1, Number(compactMatch[3]));
  }

  const memoirMatch = stem.match(/^memoir_[a-z0-9]+_(\d{4})[_-]?(\d{2})[_-]?(\d{2})$/i);
  if (memoirMatch) {
    return new Date(Number(memoirMatch[1]), Number(memoirMatch[2]) - 1, Number(memoirMatch[3]));
  }

  if (file.updated_at) {
    const parsed = new Date(file.updated_at);
    if (!Number.isNaN(parsed.getTime())) return parsed;
  }

  return null;
}

export function isFileInHorizon(
  file: DatedVaultFile,
  horizon: TimeHorizon,
  now: Date = new Date()
): boolean {
  if (horizon === "all") return true;
  const fileDate = extractVaultFileDate(file);
  if (!fileDate) return true;

  if (horizon === "30days") {
    const cutoff = new Date(now);
    cutoff.setDate(cutoff.getDate() - 30);
    return fileDate >= cutoff;
  }

  if (horizon === "month") {
    return (
      fileDate.getFullYear() === now.getFullYear() &&
      fileDate.getMonth() === now.getMonth()
    );
  }

  const currentQuarter = Math.floor(now.getMonth() / 3);
  const fileQuarter = Math.floor(fileDate.getMonth() / 3);
  return fileDate.getFullYear() === now.getFullYear() && fileQuarter === currentQuarter;
}
