/**
 * LifeMirror Companion Search & Event Mapping Helpers
 * Shared across Side Panel UI and Node verification tests.
 */

/**
 * Maps a raw sub_session_events record from the Desktop SQLite host into
 * the normalized session shape rendered by the Side Panel stream.
 * @param {object} ev
 * @returns {object}
 */
function mapDesktopEventToSession(ev) {
  let domain = "";
  if (ev && ev.primary_uri) {
    try {
      domain = new URL(ev.primary_uri).hostname.replace(/^www\./, "");
    } catch {}
  }
  if (!domain) {
    domain = (ev && ev.context_tag) || "other";
  }

  return {
    domain,
    url: (ev && ev.primary_uri) || "",
    title: (ev && ev.title) || "",
    description: (ev && ev.metadata) || "",
    tag: (ev && ev.context_tag) || "🌐 Other",
    favIconUrl: (ev && ev.icon_url) || "",
    timestamp: ev && ev.timestamp,
    duration: 60,
    profile_label: ev && ev.profile_label,
    browser_name: ev && ev.browser_name
  };
}

/**
 * Multi-term case-insensitive AND search across session title, domain,
 * description, and sanitized URL.
 * @param {object} session
 * @param {string} rawQuery
 * @returns {boolean}
 */
function sessionMatchesQuery(session, rawQuery) {
  const normalized = (rawQuery || "").trim().toLowerCase();
  if (!normalized) return true;

  const tokens = normalized.split(/\s+/).filter(Boolean);
  if (tokens.length === 0) return true;

  const haystack = [
    (session && session.title) || "",
    (session && session.domain) || "",
    (session && session.description) || "",
    (session && session.url) || ""
  ]
    .join(" ")
    .toLowerCase();

  return tokens.every((token) => haystack.includes(token));
}

if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    mapDesktopEventToSession,
    sessionMatchesQuery
  };
}

if (typeof globalThis !== "undefined") {
  globalThis.LifeMirrorSearchUtils = {
    mapDesktopEventToSession,
    sessionMatchesQuery
  };
}
