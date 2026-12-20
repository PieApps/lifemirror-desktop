import assert from "node:assert/strict";
import { buildSessionTimelineItems, doesSubEventBelongToActivity } from "../src/utils/sessionTimeline.ts";

const isBrowserApp = (appName?: string): boolean => {
  if (!appName) return false;
  const lower = appName.toLowerCase();
  return (
    lower.includes("chrome") ||
    lower.includes("firefox") ||
    lower.includes("brave") ||
    lower.includes("safari") ||
    lower.includes("opera") ||
    lower.includes("edge") ||
    lower.includes("chromium") ||
    lower === "browser"
  );
};

const extractDomain = (url?: string): string => {
  if (!url) return "";
  try {
    return new URL(url.startsWith("http") ? url : `https://${url}`).hostname.replace(/^www\./, "");
  } catch {
    return "";
  }
};

const formatCleanTitle = (rawTitle?: string): string => (rawTitle || "").trim() || "Untitled";

console.log("🧪 Running Session Timeline Verification Suite...");

// 1. Regression test for the video bug: Browser sub-events must NOT swallow Cursor activity
{
  const items = buildSessionTimelineItems({
    activities: [
      {
        id: 1,
        app_name: "Cursor",
        window_title: "vault_manager.rs — lifemirror-desktop",
        start_time: "2026-12-20T02:05:00.000Z",
        duration: 1980, // 33m
        source: "Editor",
        notes: "Reviewed lock & rekey state machine",
      },
      {
        id: 2,
        app_name: "Ghostty",
        window_title: "cargo test vault_rekey — lifemirror-desktop",
        start_time: "2026-12-20T02:38:00.000Z",
        duration: 660, // 11m
        source: "OS",
      },
      {
        id: 3,
        app_name: "Chrome",
        window_title: "rusqlite::Connection — Docs.rs",
        start_time: "2026-12-20T02:49:00.000Z",
        duration: 360, // 6m
        source: "Browser",
        url: "https://docs.rs/rusqlite/latest/rusqlite/struct.Connection.html",
      },
    ],
    subEvents: [
      {
        id: 101,
        session_type: "Browser",
        parent_app_name: "Google Chrome",
        title: "rusqlite::Connection — Docs.rs",
        primary_uri: "https://docs.rs/rusqlite/latest/rusqlite/struct.Connection.html",
        timestamp: "2026-12-20T02:06:00.000Z", // fired during Cursor window!
      },
      {
        id: 102,
        session_type: "Browser",
        parent_app_name: "Google Chrome",
        title: "SQLCipher API Reference",
        primary_uri: "https://www.zetetic.net/sqlcipher/sqlcipher-api/",
        timestamp: "2026-12-20T02:51:00.000Z", // inside Chrome window
      },
    ],
    fallbackAppName: "Cursor",
    fallbackTotalDuration: 3000,
    endTime: "2026-12-20T02:55:00.000Z",
    isBrowserApp,
    formatCleanTitle,
    extractDomain,
  });

  const cursorItem = items.find((it) => it.app === "Cursor");
  assert.ok(cursorItem, "Cursor activity must remain visible in timeline items");
  assert.equal(cursorItem.duration, 1980, "Cursor must retain its full 33m (1980s)");
  assert.equal(cursorItem.notes, "Reviewed lock & rekey state machine", "Cursor must keep its reflection note");

  const ghosttyItem = items.find((it) => it.app === "Ghostty");
  assert.ok(ghosttyItem, "Ghostty activity must remain visible");
  assert.equal(ghosttyItem.duration, 660, "Ghostty must retain 11m (660s)");

  const docsConcurrent = items.find((it) => it.title.includes("Docs.rs") && !it.isActivity);
  if (docsConcurrent) {
    assert.equal(docsConcurrent.duration, 0, "Concurrent background browser sub-event must not invent extra minutes");
    assert.equal(docsConcurrent.notes, undefined, "Browser sub-event must never steal Cursor's reflection note");
  }

  const totalSec = items.reduce((sum, it) => sum + it.duration, 0);
  assert.equal(totalSec, 3000, "Total item durations must sum 1:1 to 50m (3000s)");
  console.log("  ✅ Video regression scenario verified (no Cursor swallowing, 1:1 50m sum)");
}

// 2. Editor sub-events DO match their own Editor activity and split duration cleanly
{
  const items = buildSessionTimelineItems({
    activities: [
      {
        id: 10,
        app_name: "Cursor",
        window_title: "lifemirror-desktop",
        start_time: "2026-12-20T03:00:00.000Z",
        duration: 600,
        source: "Editor",
        notes: "Refactored sidebar",
      },
    ],
    subEvents: [
      {
        id: 201,
        session_type: "Editor",
        parent_app_name: "Cursor",
        title: "TimelineSidebar.tsx",
        timestamp: "2026-12-20T03:00:00.000Z",
      },
      {
        id: 202,
        session_type: "Editor",
        parent_app_name: "Cursor",
        title: "sessionTimeline.ts",
        timestamp: "2026-12-20T03:04:00.000Z",
      },
    ],
    fallbackAppName: "Cursor",
    fallbackTotalDuration: 600,
    endTime: "2026-12-20T03:10:00.000Z",
    isBrowserApp,
    formatCleanTitle,
    extractDomain,
  });

  assert.equal(items.length, 2);
  assert.equal(items[0].title, "TimelineSidebar.tsx");
  assert.equal(items[0].duration, 240);
  assert.equal(items[0].notes, "Refactored sidebar");
  assert.equal(items[1].title, "sessionTimeline.ts");
  assert.equal(items[1].duration, 360);
  console.log("  ✅ Editor sub-event splitting verified");
}

// 3. Browser-only MemoryNode (no originalActivities) allocates bounded duration
{
  const items = buildSessionTimelineItems({
    activities: [],
    subEvents: [
      {
        id: 301,
        session_type: "Browser",
        parent_app_name: "Google Chrome",
        title: "SQLCipher API Reference",
        primary_uri: "https://www.zetetic.net/sqlcipher/sqlcipher-api/",
        timestamp: "2026-12-20T04:00:00.000Z",
      },
      {
        id: 302,
        session_type: "Browser",
        parent_app_name: "Google Chrome",
        title: "rusqlite::Connection — Docs.rs",
        primary_uri: "https://docs.rs/rusqlite",
        timestamp: "2026-12-20T04:03:00.000Z",
      },
    ],
    fallbackAppName: "Chrome",
    fallbackTotalDuration: 300,
    endTime: "2026-12-20T04:05:00.000Z",
    isBrowserApp,
    formatCleanTitle,
    extractDomain,
  });

  assert.equal(items.length, 2);
  assert.equal(items[0].duration, 180);
  assert.equal(items[1].duration, 120);
  console.log("  ✅ Browser-only fallback allocation verified");
}

// 4. App compatibility predicate checks
{
  assert.equal(
    doesSubEventBelongToActivity(
      { session_type: "Browser", parent_app_name: "Google Chrome" },
      { app_name: "Chrome", source: "Browser" },
      isBrowserApp
    ),
    true
  );
  assert.equal(
    doesSubEventBelongToActivity(
      { session_type: "Browser", parent_app_name: "Google Chrome" },
      { app_name: "Cursor", source: "Editor" },
      isBrowserApp
    ),
    false
  );
  assert.equal(
    doesSubEventBelongToActivity(
      { session_type: "Browser", parent_app_name: "Firefox" },
      { app_name: "Google Chrome", source: "Browser" },
      isBrowserApp
    ),
    false
  );
  console.log("  ✅ App compatibility rules verified");
}
