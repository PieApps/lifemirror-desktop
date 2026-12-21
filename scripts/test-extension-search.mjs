import assert from "assert";
import "../companion-extension/domain-rules.js";
import "../companion-extension/search-utils.js";

const { isNavigableHostname } = globalThis.LifeMirrorDomainRules;
const { mapDesktopEventToSession, sessionMatchesQuery } = globalThis.LifeMirrorSearchUtils;

console.log("🔍 Running Extension Search Verification Suite...");

// 0. Test isNavigableHostname guards
{
  assert.strictEqual(isNavigableHostname("youtube.com"), true);
  assert.strictEqual(isNavigableHostname("work.internal"), true);
  assert.strictEqual(isNavigableHostname("127.0.0.1"), true);
  assert.strictEqual(isNavigableHostname("localhost"), true);
  assert.strictEqual(isNavigableHostname("other"), false, "'other' has no dot and must not be navigable");
  assert.strictEqual(isNavigableHostname("💻 Development"), false, "Category tag must not be navigable");
  assert.strictEqual(isNavigableHostname(""), false);
  console.log("  ✅ Hostname navigability checks verified");
}

// 1. Test Desktop Event Mapping (primary_uri domain extraction before context_tag)
{
  const mapped = mapDesktopEventToSession({
    primary_uri: "https://www.github.com/pieapps/lifemirror-desktop/issues/42",
    title: "Fix search issue #42",
    metadata: "Investigating sidepanel query bug",
    context_tag: "💻 Development",
    icon_url: "https://github.com/favicon.ico",
    timestamp: "2026-12-08T10:01:00Z",
    profile_label: "Work",
    browser_name: "Chrome",
    duration_seconds: 240
  });

  assert.strictEqual(mapped.domain, "github.com", "Domain should come from primary_uri hostname without www.");
  assert.strictEqual(mapped.tag, "💻 Development", "Tag should preserve context_tag");
  assert.strictEqual(mapped.duration, 240, "Duration should preserve duration_seconds");
  assert.strictEqual(mapped.url, "https://www.github.com/pieapps/lifemirror-desktop/issues/42");
  assert.strictEqual(mapped.description, "Investigating sidepanel query bug");

  const fallbackMapped = mapDesktopEventToSession({
    primary_uri: "not-a-valid-url",
    title: "Fallback Entry",
    context_tag: "work.internal"
  });
  assert.strictEqual(fallbackMapped.domain, "work.internal", "Should fall back to context_tag when URI is invalid and tag is a hostname");

  const categoryFallbackMapped = mapDesktopEventToSession({
    primary_uri: "",
    title: "Missing URI Entry",
    context_tag: "💻 Development"
  });
  assert.strictEqual(categoryFallbackMapped.domain, "other", "Must NOT treat category emoji tag as domain");
  assert.strictEqual(categoryFallbackMapped.tag, "💻 Development");

  const emptyMapped = mapDesktopEventToSession({});
  assert.strictEqual(emptyMapped.domain, "other", "Should fall back to 'other' when both URI and tag are missing");

  console.log("  ✅ Desktop event domain mapping verified");
}

// 2. Test Multi-Term AND Search Matching across title, domain, description, and URL
{
  const session = {
    domain: "github.com",
    url: "https://github.com/pieapps/lifemirror-desktop/issues/42",
    title: "Fix search issue #42",
    description: "Investigating sidepanel query bug"
  };

  assert.strictEqual(sessionMatchesQuery(session, ""), true, "Empty query matches everything");
  assert.strictEqual(sessionMatchesQuery(session, "   "), true, "Whitespace-only query matches everything");
  assert.strictEqual(sessionMatchesQuery(session, "GITHUB"), true, "Case-insensitive domain match");
  assert.strictEqual(sessionMatchesQuery(session, "issues/42"), true, "Sanitized URL path match");
  assert.strictEqual(sessionMatchesQuery(session, "sidepanel bug"), true, "Multi-term AND within description");
  assert.strictEqual(sessionMatchesQuery(session, "github sidepanel issues/42"), true, "Multi-term AND spanning domain, description, and URL");
  assert.strictEqual(sessionMatchesQuery(session, "github nonexistent"), false, "All tokens must match (AND semantics)");

  console.log("  ✅ Multi-term AND query matching verified");
}
