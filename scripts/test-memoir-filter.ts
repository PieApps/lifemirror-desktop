import assert from "node:assert/strict";
import { extractVaultFileDate, isFileInHorizon } from "../src/utils/memoirFilter.ts";

console.log("🧪 Running Memoir Horizon Filter Verification Suite...");

const now = new Date(2026, 11, 20); // Dec 20, 2026 (Q4)

const decDaily = { name: "daily_2026-12-20.md", updated_at: "" };
const novSession = { name: "20261125_0900_audit.md", updated_at: "" };
const octPeriodic = { name: "monthly_2026-10.md", updated_at: "" };
const augSession = { name: "20260815_1200_summer.md", updated_at: "" };

assert.equal(extractVaultFileDate(decDaily)?.getMonth(), 11);
assert.equal(extractVaultFileDate(novSession)?.getMonth(), 10);
assert.equal(
  extractVaultFileDate({ name: "memoir_30days_2026_11_24.md", updated_at: "" })?.getDate(),
  24
);
assert.equal(
  extractVaultFileDate({ name: "memoir_30days_20261124.md", updated_at: "" })?.getMonth(),
  10
);

// Month (Dec 2026)
assert.equal(isFileInHorizon(decDaily, "month", now), true);
assert.equal(isFileInHorizon(novSession, "month", now), false);

// 30 days (Nov 20 - Dec 20, 2026)
assert.equal(isFileInHorizon(decDaily, "30days", now), true);
assert.equal(isFileInHorizon(novSession, "30days", now), true);
assert.equal(isFileInHorizon(octPeriodic, "30days", now), false);

// Quarter (Q4 2026: Oct-Dec)
assert.equal(isFileInHorizon(octPeriodic, "quarter", now), true);
assert.equal(isFileInHorizon(augSession, "quarter", now), false);

// All
assert.equal(isFileInHorizon(augSession, "all", now), true);

console.log("  ✅ Memoir horizon filtering verified across 30days, month, quarter, and all");
