/**
 * LifeMirror Domain Rules & Matching Engine
 * Shared matching spec implementation for Chrome Extension & React UI.
 * Verifiable against shared/domain-rules-vectors.json.
 */

// Common ICANN TLDs, ccTLDs, and multi-tenant hosting platforms to reject as bare rules
const BARE_SUFFIXES = new Set([
  // Generic TLDs
  "com", "org", "net", "edu", "gov", "mil", "int", "io", "ai", "co", "app", "dev", "me", "info", "biz",
  // Common multi-part ccTLDs
  "co.uk", "org.uk", "gov.uk", "ac.uk", "co.in", "net.in", "org.in", "gen.in",
  "com.au", "net.au", "org.au", "edu.au", "gov.au",
  "co.jp", "ne.jp", "or.jp", "ac.jp", "go.jp",
  "co.nz", "net.nz", "org.nz", "govt.nz",
  "com.br", "net.br", "org.br", "gov.br",
  "com.cn", "net.cn", "org.cn", "gov.cn",
  "com.de", "co.za", "co.kr", "com.mx", "com.sg", "com.hk", "com.tw",
  // Private / Multi-tenant hosting domains (reject bare roots to avoid collateral blocking)
  "github.io", "vercel.app", "blogspot.com", "pages.dev", "netlify.app", "herokuapp.com", "gitlab.io", "web.app", "firebaseapp.com"
]);

function isIpAddress(host) {
  // IPv4 regex
  if (/^(\d{1,3}\.){3}\d{1,3}$/.test(host)) {
    return host.split(".").every(num => {
      const n = parseInt(num, 10);
      return n >= 0 && n <= 255;
    });
  }
  // IPv6 check
  return host.includes(":") && !host.includes(".");
}

/**
 * Normalizes user input or a raw URL into a clean bare hostname.
 * @param {string} input 
 * @returns {{ valid: boolean, domain?: string, error?: string }}
 */
function normalizeDomain(input) {
  if (!input || typeof input !== "string") {
    return { valid: false, error: "Domain or URL cannot be empty" };
  }

  const trimmed = input.trim();
  if (!trimmed) {
    return { valid: false, error: "Domain or URL cannot be empty" };
  }

  let hostCandidate = trimmed;
  // If not containing scheme, prepend dummy http:// to let URL parser handle credentials/ports/paths
  const urlCandidate = trimmed.includes("://") ? trimmed : `http://${trimmed}`;

  try {
    const parsed = new URL(urlCandidate);
    hostCandidate = parsed.hostname;
  } catch {
    return { valid: false, error: `Invalid domain format: ${trimmed}` };
  }

  if (!hostCandidate) {
    return { valid: false, error: "Missing hostname" };
  }

  let host = hostCandidate.toLowerCase();

  // Strip trailing dots
  while (host.endsWith(".")) {
    host = host.slice(0, -1);
  }

  // Strip leading www.
  if (host.startsWith("www.")) {
    host = host.slice(4);
  }

  if (!host) {
    return { valid: false, error: "Domain cannot be empty" };
  }

  // Allow localhost and IP addresses
  if (host === "localhost" || isIpAddress(host)) {
    return { valid: true, domain: host };
  }

  // Check bare public/private suffix
  if (BARE_SUFFIXES.has(host)) {
    return { valid: false, error: `'${host}' is a bare public or multi-tenant hosting suffix and cannot be excluded` };
  }

  // Must contain at least one dot
  if (!host.includes(".")) {
    return { valid: false, error: "Domain must contain a valid TLD" };
  }

  return { valid: true, domain: host };
}

/**
 * Checks whether candidateHost matches ruleDomain.
 * @param {string} candidateHost 
 * @param {string} ruleDomain 
 * @param {boolean} [includeSubdomains=true] 
 * @returns {boolean}
 */
function hostMatches(candidateHost, ruleDomain, includeSubdomains = true) {
  if (!candidateHost || !ruleDomain) return false;

  let cand = candidateHost.trim().toLowerCase();
  while (cand.endsWith(".")) cand = cand.slice(0, -1);
  if (cand.startsWith("www.")) cand = cand.slice(4);

  let rule = ruleDomain.trim().toLowerCase();
  while (rule.endsWith(".")) rule = rule.slice(0, -1);
  if (rule.startsWith("www.")) rule = rule.slice(4);

  if (!cand || !rule) {
    return false;
  }

  if (cand === rule) {
    return true;
  }

  if (!includeSubdomains) {
    return false;
  }

  // IP addresses and localhost do not have subdomains
  if (rule === "localhost" || isIpAddress(rule)) {
    return false;
  }

  return cand.endsWith(`.${rule}`);
}

const YOUTUBE_HOSTS = new Set([
  "youtube.com",
  "m.youtube.com",
  "music.youtube.com",
  "youtube-nocookie.com"
]);

function getYoutubeAllowedParam(parsed) {
  const host = parsed.hostname.toLowerCase().replace(/\.+$/, "").replace(/^www\./, "");
  if (!YOUTUBE_HOSTS.has(host)) return null;
  const path = parsed.pathname.toLowerCase().replace(/\/+$/, "");
  if (path === "/watch") return "v";
  if (path === "/playlist") return "list";
  return null;
}

/**
 * Checks whether a value is a navigable hostname (requires a dot, except localhost).
 * Rejects bare words like "other", browser names, and category labels with spaces/emojis.
 * @param {string} value
 * @returns {boolean}
 */
function isNavigableHostname(value) {
  if (!value || typeof value !== "string") return false;
  const clean = value.trim().toLowerCase().replace(/\.+$/, "");
  if (!clean || /\s/.test(clean)) return false;
  if (clean === "localhost") return true;
  return /^[a-z0-9-]+(\.[a-z0-9-]+)+$/i.test(clean);
}

/**
 * Strips query parameters, hash fragments, and embedded authentication credentials from a URL.
 * Preserves only allowlisted YouTube media identifiers (v on /watch, list on /playlist).
 * @param {string} rawUrl 
 * @returns {string}
 */
function sanitizeUrl(rawUrl) {
  if (!rawUrl) return "";
  try {
    const parsed = new URL(rawUrl);
    const allowedKey = getYoutubeAllowedParam(parsed);
    const keptVal = allowedKey ? parsed.searchParams.get(allowedKey) : null;
    if (allowedKey && keptVal) {
      const kept = new URLSearchParams();
      kept.set(allowedKey, keptVal);
      parsed.search = `?${kept.toString()}`;
    } else {
      parsed.search = "";
    }
    parsed.hash = "";
    parsed.username = "";
    parsed.password = "";
    return parsed.toString();
  } catch {
    // Fallback: manual truncation
    let clean = rawUrl;
    const slashIdx = clean.indexOf("://");
    const atIdx = clean.indexOf("@");
    if (slashIdx !== -1 && atIdx !== -1 && atIdx > slashIdx) {
      clean = clean.slice(0, slashIdx + 3) + clean.slice(atIdx + 1);
    }
    const qIdx = clean.indexOf("?");
    if (qIdx !== -1) clean = clean.slice(0, qIdx);
    const hIdx = clean.indexOf("#");
    if (hIdx !== -1) clean = clean.slice(0, hIdx);
    return clean;
  }
}

/**
 * Sanitizes page titles for search engines (and YouTube search result pages)
 * to prevent query terms from leaking.
 * @param {string} host 
 * @param {string} rawTitle 
 * @param {string} [rawUrl=""]
 * @returns {string}
 */
function sanitizePageTitle(host, rawTitle, rawUrl = "") {
  if (!host) return rawTitle || "";
  let h = host.toLowerCase().replace(/\.+$/, "");
  if (h.startsWith("www.")) h = h.slice(4);

  if (YOUTUBE_HOSTS.has(h) && rawUrl) {
    let path = "";
    try {
      path = new URL(rawUrl).pathname.toLowerCase();
    } catch {
      path = rawUrl.split("?")[0].split("#")[0].toLowerCase();
    }
    const normalizedPath = path.replace(/\/+$/, "");
    if (h === "music.youtube.com" && normalizedPath === "/search") {
      return "YouTube Music Search";
    }
    if (normalizedPath === "/results") {
      return "YouTube Search";
    }
  }

  if (h === "google.com" || h.startsWith("google.")) {
    return "Google Search";
  }
  if (h === "duckduckgo.com") {
    return "DuckDuckGo Search";
  }
  if (h === "bing.com" || h.startsWith("bing.")) {
    return "Bing Search";
  }
  if (h === "search.yahoo.com" || h === "yahoo.com") {
    return "Yahoo Search";
  }
  if (h === "baidu.com" || h.startsWith("baidu.")) {
    return "Baidu Search";
  }
  if (h === "ecosia.org") {
    return "Ecosia Search";
  }
  if (h === "yandex.com" || h === "yandex.ru") {
    return "Yandex Search";
  }
  if (h === "search.brave.com" || h === "brave.com") {
    return "Brave Search";
  }
  if (h === "startpage.com" || h.endsWith(".startpage.com")) {
    return "Startpage Search";
  }
  if (h === "kagi.com") {
    return "Kagi Search";
  }
  if (h === "qwant.com" || h.endsWith(".qwant.com")) {
    return "Qwant Search";
  }

  return rawTitle || "";
}

// Export for ES modules, CommonJS, and Browser window
if (typeof module !== "undefined" && module.exports) {
  module.exports = {
    normalizeDomain,
    hostMatches,
    isNavigableHostname,
    sanitizeUrl,
    sanitizePageTitle,
    BARE_SUFFIXES
  };
}

if (typeof globalThis !== "undefined") {
  globalThis.LifeMirrorDomainRules = {
    normalizeDomain,
    hostMatches,
    isNavigableHostname,
    sanitizeUrl,
    sanitizePageTitle,
    BARE_SUFFIXES
  };
}

