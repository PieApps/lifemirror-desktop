/**
 * Formats a compact YYYYMMDD date string into a readable date like "Nov 23, 2026".
 * Returns null if the string is not a valid calendar date.
 */
export function formatCompactVaultDate(compact: string): string | null {
  if (!/^\d{8}$/.test(compact)) return null;
  const y = Number(compact.slice(0, 4));
  const m = Number(compact.slice(4, 6));
  const d = Number(compact.slice(6, 8));
  if (m < 1 || m > 12 || d < 1 || d > 31) return null;
  const dt = new Date(y, m - 1, d);
  if (dt.getFullYear() !== y || dt.getMonth() !== m - 1 || dt.getDate() !== d) {
    return null;
  }
  return dt.toLocaleDateString("en-US", {
    month: "short",
    day: "numeric",
    year: "numeric",
  });
}

export function toReadableWords(text: string): string {
  return text
    .replace(/[-_\s]+/g, " ")
    .trim()
    .split(/\s+/)
    .filter(Boolean)
    .map((word) => {
      const lower = word.toLowerCase();
      if (lower === "ide") return "IDE";
      return word.charAt(0).toUpperCase() + word.slice(1);
    })
    .join(" ");
}

/**
 * Formats raw session filenames or legacy wikilink aliases such as:
 * - "20261123_session_651_chrome----other--session.md"
 * - "20261123 session 651 chrome----other--session"
 * - "20261124_act_399_antigravity-ide"
 * - "20261124_0358_lifemirror-desktop-flow"
 * into readable labels like "Nov 23, 2026 · Chrome Other".
 * Returns null when the input does not begin with a valid YYYYMMDD prefix.
 */
export function formatRawSessionTitle(raw: string): string | null {
  let clean = raw.trim();
  if (clean.startsWith("sessions/")) {
    clean = clean.slice("sessions/".length);
  }
  if (clean.endsWith(".md")) {
    clean = clean.slice(0, -3);
  }

  const prefixMatch = clean.match(/^(\d{8})[_\s]+(.+)$/);
  if (!prefixMatch) return null;

  const dateLabel = formatCompactVaultDate(prefixMatch[1]);
  if (!dateLabel) return null;

  let rest = prefixMatch[2].trim();
  let timeLabel = "";

  const recordMatch = rest.match(/^(?:session|act)[_\s]+\d+[_\s]+(.+)$/i);
  if (recordMatch) {
    rest = recordMatch[1];
  } else {
    const timeMatch = rest.match(/^(\d{4,6})[_\s]+(.+)$/);
    if (timeMatch) {
      const hh = Number(timeMatch[1].slice(0, 2));
      const mm = Number(timeMatch[1].slice(2, 4));
      if (hh <= 23 && mm <= 59) {
        timeLabel = `${timeMatch[1].slice(0, 2)}:${timeMatch[1].slice(2, 4)}`;
      }
      rest = timeMatch[2];
    }
  }

  let body = rest.replace(/[-_\s]+/g, " ").trim();
  if (recordMatch) {
    body = body.replace(/\s+session$/i, "").trim();
  }

  const title = toReadableWords(body) || "Session Note";
  return timeLabel ? `${dateLabel} · ${timeLabel} · ${title}` : `${dateLabel} · ${title}`;
}

/**
 * Formats periodic vault note names (daily_YYYY-MM-DD, weekly_YYYY-Www, monthly_YYYY-MM).
 */
export function formatPeriodicTitle(nameOrStem: string): string {
  const stem = nameOrStem.replace(/\.md$/, "");

  if (stem.startsWith("daily_")) {
    const datePart = stem.replace("daily_", "");
    const [y, m, d] = datePart.split("-").map(Number);
    const dateObj = new Date(y, m - 1, d);
    if (y && m && d && !isNaN(dateObj.getTime())) {
      const weekday = dateObj.toLocaleDateString("en-US", { weekday: "short" });
      const month = dateObj.toLocaleDateString("en-US", { month: "short" });
      return `${weekday}, ${month} ${d} Review`;
    }
    return `Daily Review (${datePart})`;
  }

  if (stem.startsWith("weekly_")) {
    const weekPart = stem.replace("weekly_", "");
    const match = weekPart.match(/(\d{4})-W(\d{2})/);
    if (match) {
      return `Week ${parseInt(match[2], 10)} Review`;
    }
    return `Weekly Review (${weekPart})`;
  }

  if (stem.startsWith("monthly_")) {
    const monthPart = stem.replace("monthly_", "");
    const [y, m] = monthPart.split("-").map(Number);
    const dateObj = new Date(y, m - 1, 1);
    if (y && m && !isNaN(dateObj.getTime())) {
      const monthName = dateObj.toLocaleDateString("en-US", { month: "long", year: "numeric" });
      return `${monthName} Review`;
    }
    return `Monthly Review (${monthPart})`;
  }

  if (stem.startsWith("memoir_")) {
    const match = stem.match(/^memoir_([a-z0-9]+)_(\d{4})[_-]?(\d{2})[_-]?(\d{2})$/i);
    if (match) {
      const horizonLabels: Record<string, string> = {
        "30days": "30-Day Report",
        month: "Monthly Report",
        quarter: "Quarterly Report",
        all: "Summary Report",
      };
      const label = horizonLabels[match[1].toLowerCase()] || "Summary Report";
      const dateLabel = formatCompactVaultDate(`${match[2]}${match[3]}${match[4]}`);
      return dateLabel ? `${label} (${dateLabel})` : label;
    }
    return toReadableWords(stem);
  }

  return toReadableWords(stem);
}
