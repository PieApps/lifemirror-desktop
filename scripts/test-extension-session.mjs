import assert from "assert";

// Minimal chrome.* mock before importing session-tracker.js
const localStore = {};
const sessionStore = {};
const tabFixtures = new Map();

globalThis.chrome = {
  runtime: {
    id: "test-ext-id",
    sendNativeMessage: null
  },
  action: {
    setBadgeText: async () => {},
    setBadgeBackgroundColor: async () => {}
  },
  tabs: {
    get: async (tabId) => tabFixtures.get(tabId) || null
  },
  storage: {
    local: {
      get: async (keys) => {
        if (keys === null) return { ...localStore };
        const arr = Array.isArray(keys) ? keys : [keys];
        const out = {};
        for (const k of arr) {
          if (Object.prototype.hasOwnProperty.call(localStore, k)) {
            out[k] = structuredClone(localStore[k]);
          }
        }
        return out;
      },
      set: async (obj) => {
        for (const [k, v] of Object.entries(obj)) {
          localStore[k] = structuredClone(v);
        }
      },
      remove: async (keys) => {
        const arr = Array.isArray(keys) ? keys : [keys];
        for (const k of arr) delete localStore[k];
      },
      clear: async () => {
        for (const k of Object.keys(localStore)) delete localStore[k];
      }
    },
    session: {
      get: async (keys) => {
        const arr = Array.isArray(keys) ? keys : [keys];
        const out = {};
        for (const k of arr) {
          if (Object.prototype.hasOwnProperty.call(sessionStore, k)) {
            out[k] = structuredClone(sessionStore[k]);
          }
        }
        return out;
      },
      set: async (obj) => {
        for (const [k, v] of Object.entries(obj)) {
          sessionStore[k] = structuredClone(v);
        }
      },
      remove: async (keys) => {
        const arr = Array.isArray(keys) ? keys : [keys];
        for (const k of arr) delete sessionStore[k];
      }
    }
  }
};

const tracker = await import("../companion-extension/session-tracker.js");

console.log("🎬 Running Extension Session Tracker Verification Suite...");

// 1. Test title-before-URL event order (Video B title fires while tab.url is still Video A)
{
  await tracker.clearLocalData();
  const tabA = {
    id: 1,
    active: true,
    incognito: false,
    url: "https://www.youtube.com/watch?v=vidA&t=10s",
    title: "Video A - YouTube"
  };
  tabFixtures.set(1, tabA);
  await tracker.reportTabActivity(1, { status: "complete" }, tabA);
  const sessA = tracker.getCurrentSession();
  assert.strictEqual(sessA.url, "https://www.youtube.com/watch?v=vidA");
  assert.strictEqual(sessA.title, "Video A - YouTube");

  // Backdate startTime so switching commits Video A to local daily storage
  sessA.startTime = Date.now() - 10_000;

  // Title-only event fires FIRST with Video B's title while tab.url is STILL Video A
  const staleUrlTab = {
    id: 1,
    active: true,
    incognito: false,
    url: "https://www.youtube.com/watch?v=vidA&t=10s",
    title: "Video B - YouTube"
  };
  tabFixtures.set(1, staleUrlTab);
  tracker.queueSessionActivity(1, { title: "Video B - YouTube" }, staleUrlTab);

  // Immediately afterward, URL change fires for Video B (must cancel pending title timer!)
  const tabB = {
    id: 1,
    active: true,
    incognito: false,
    url: "https://www.youtube.com/watch?v=vidB&si=xyz",
    title: "Video B - YouTube"
  };
  tabFixtures.set(1, tabB);
  tracker.queueSessionActivity(1, { url: tabB.url }, tabB);
  await tracker.waitForSessionQueue();

  const sessB = tracker.getCurrentSession();
  assert.strictEqual(sessB.url, "https://www.youtube.com/watch?v=vidB");
  assert.strictEqual(sessB.title, "Video B - YouTube");

  const todayKey = tracker.getTodayKey();
  const day = localStore[todayKey];
  assert.ok(day && day.recentSessions.length === 1, "Video A should be recorded once");
  assert.strictEqual(day.recentSessions[0].url, "https://www.youtube.com/watch?v=vidA");
  assert.strictEqual(day.recentSessions[0].title, "Video A - YouTube", "Video A must NOT be overwritten by Video B title");
  console.log("  ✅ Title-before-URL SPA ordering verified");
}

// 2. Test unread counter normalization & YouTube /results title masking
{
  assert.strictEqual(tracker.normalizeTabTitle("(12) Slack | engineering"), "Slack | engineering");
  assert.strictEqual(tracker.normalizeTabTitle("(99+) Inbox - Mail"), "Inbox - Mail");

  const searchTab = {
    id: 2,
    active: true,
    incognito: false,
    url: "https://www.youtube.com/results?search_query=private+medical+query",
    title: "private medical query - YouTube"
  };
  await tracker.reportTabActivity(2, { status: "complete" }, searchTab);
  const current = tracker.getCurrentSession();
  assert.strictEqual(current.url, "https://www.youtube.com/results");
  assert.strictEqual(current.title, "YouTube Search");
  console.log("  ✅ Counter stripping and YouTube /results title masking verified");
}

// 3. Test URL + date tag revision, offline queue, LRU/TTL cap, and privacy pruning on delete/purge
{
  await tracker.clearLocalData();
  const vidUrl = "https://www.youtube.com/watch?v=vidC&t=5s";
  const tabC = {
    id: 3,
    active: true,
    incognito: false,
    url: vidUrl,
    title: "Rust Talk - YouTube"
  };
  await tracker.reportTabActivity(3, { status: "complete" }, tabC);
  const todayDate = tracker.getLocalDateString();

  await tracker.updateCategoryTag({
    url: vidUrl,
    date: todayDate,
    newCategory: "💻 Development"
  });
  assert.strictEqual(tracker.getCurrentSession().tag, "💻 Development");
  assert.strictEqual(sessionStore.active_session.tag, "💻 Development", "Active session must be persisted");

  const reclassified = await tracker.classifyTab(
    "https://www.youtube.com/watch?v=vidC&t=99s",
    "Rust Talk - YouTube",
    "www.youtube.com"
  );
  assert.strictEqual(reclassified, "💻 Development");

  // Other YouTube video stays Media / Learning
  const otherVideo = await tracker.classifyTab(
    "https://www.youtube.com/watch?v=otherVid",
    "Music Mix - YouTube",
    "www.youtube.com"
  );
  assert.strictEqual(otherVideo, "🎬 Media / Learning");

  // Offline queue deduplication + date preservation + privacy purge on deleteSingleSession
  await tracker.enqueuePendingTagUpdate({
    url: vidUrl,
    date: "2026-12-20",
    tag: "💻 Development",
    profileId: "prof_1"
  });
  await tracker.enqueuePendingTagUpdate({
    url: vidUrl,
    date: "2026-12-20",
    tag: "📚 Research & Docs",
    profileId: "prof_1"
  });
  assert.strictEqual(localStore.pending_tag_updates.length, 1);
  assert.strictEqual(localStore.pending_tag_updates[0].tag, "📚 Research & Docs");
  assert.strictEqual(localStore.pending_tag_updates[0].date, "2026-12-20");

  await tracker.deleteSingleSession("youtube.com", "Rust Talk - YouTube", vidUrl);
  assert.strictEqual(
    Object.prototype.hasOwnProperty.call(localStore.url_tag_overrides, "https://www.youtube.com/watch?v=vidC"),
    false,
    "Deleting session must clear matching url_tag_overrides"
  );
  assert.strictEqual(localStore.pending_tag_updates.length, 0, "Deleting session must clear matching pending_tag_updates");

  // LRU + TTL pruning (max 200 entries, 30d TTL)
  const bigMap = {};
  const now = Date.now();
  for (let i = 0; i < 205; i++) {
    bigMap[`https://example.com/p/${i}`] = { tag: "💻 Development", updatedAt: now + i };
  }
  bigMap["https://example.com/expired"] = {
    tag: "💻 Development",
    updatedAt: now - 31 * 24 * 60 * 60 * 1000
  };
  const pruned = tracker.pruneUrlOverridesMap(bigMap, now + 1000);
  assert.strictEqual(Object.keys(pruned).length, 200);
  assert.strictEqual(Object.prototype.hasOwnProperty.call(pruned, "https://example.com/expired"), false);
  assert.strictEqual(Object.prototype.hasOwnProperty.call(pruned, "https://example.com/p/0"), false);

  console.log("  ✅ Tag revision scoping, offline queue, LRU/TTL, and privacy pruning verified");
}

console.log("🎉 All Extension Session Tracker Tests PASSED!");
