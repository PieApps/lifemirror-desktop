import assert from "node:assert/strict";
import {
  formatCompactVaultDate,
  formatPeriodicTitle,
  formatRawSessionTitle,
  toReadableWords,
} from "../src/utils/vaultFormatting.ts";

console.log("🧪 Running Vault Title & Date Formatting Verification Suite...");

assert.equal(formatCompactVaultDate("20261123"), "Nov 23, 2026");
assert.equal(formatCompactVaultDate("20261124"), "Nov 24, 2026");
assert.equal(formatCompactVaultDate("20261345"), null);
assert.equal(formatCompactVaultDate("notadate"), null);

assert.equal(
  formatRawSessionTitle("20261123 session 651 chrome----other--session"),
  "Nov 23, 2026 · Chrome Other"
);
assert.equal(
  formatRawSessionTitle("20261123_session_651_chrome----other--session.md"),
  "Nov 23, 2026 · Chrome Other"
);
assert.equal(
  formatRawSessionTitle("20261123 session 633 antigravity-ide-session"),
  "Nov 23, 2026 · Antigravity IDE"
);
assert.equal(
  formatRawSessionTitle("20261123 session 638 google-chrome-session"),
  "Nov 23, 2026 · Google Chrome"
);
assert.equal(
  formatRawSessionTitle("20261124 act 399 antigravity-ide"),
  "Nov 24, 2026 · Antigravity IDE"
);
assert.equal(
  formatRawSessionTitle("20261124 0358 lifemirror-desktop-flow"),
  "Nov 24, 2026 · 03:58 · Lifemirror Desktop Flow"
);

// Non-raw labels and custom aliases should pass through untouched (null)
assert.equal(formatRawSessionTitle("11:20 PM – Chrome (12m)"), null);
assert.equal(formatRawSessionTitle("index"), null);

assert.equal(formatPeriodicTitle("daily_2026-11-24.md"), "Tue, Nov 24 Review");
assert.equal(formatPeriodicTitle("weekly_2026-W48.md"), "Week 48 Review");
assert.equal(formatPeriodicTitle("monthly_2026-11.md"), "November 2026 Review");
assert.equal(formatPeriodicTitle("memoir_30days_2026_11_24.md"), "30-Day Memoir (Nov 24, 2026)");
assert.equal(formatPeriodicTitle("memoir_30days_20261124.md"), "30-Day Memoir (Nov 24, 2026)");
assert.equal(formatPeriodicTitle("memoir_month_2026_12_20.md"), "Monthly Memoir (Dec 20, 2026)");

assert.equal(toReadableWords("chrome----other--app"), "Chrome Other App");

console.log("  ✅ Vault session titles, dates, and periodic labels verified");
