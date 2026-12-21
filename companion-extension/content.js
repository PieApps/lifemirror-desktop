/**
 * LifeMirror Content Script
 * Extracts high-level page description (meta/og) for local-first reflection.
 * 100% on-device, strictly privacy-preserving (no forms, inputs, or sensitive tokens).
 */

(function () {
  // Incognito isolation is enforced by "incognito": "not_allowed" in manifest.json.
  // No code-level guard needed here — the content script is never injected in private windows.

  const initialHref = window.location.href;
  let hasSpaNavigated = false;
  let spaTimer = null;

  function cleanText(raw, maxLen = 160) {
    if (!raw || typeof raw !== "string") return null;
    const cleaned = raw
      .replace(/[\x00-\x1F\x7F\u202A-\u202E\u2066-\u2069]/g, " ")
      .trim()
      .replace(/\s+/g, " ");
    return cleaned.length > 0 ? cleaned.slice(0, maxLen) : null;
  }

  function isYoutubeHost() {
    const host = window.location.hostname.toLowerCase().replace(/^www\./, "");
    return (
      host === "youtube.com" ||
      host === "m.youtube.com" ||
      host === "music.youtube.com" ||
      host === "youtube-nocookie.com"
    );
  }

  function getLiveYoutubeDescription() {
    const ytSelectors = [
      "ytd-watch-metadata #attributed-snippet-text",
      "ytd-watch-metadata #description-inline-expander yt-attributed-string",
      "ytd-watch-metadata #description-inner"
    ];
    for (const sel of ytSelectors) {
      const el = document.querySelector(sel);
      if (el && el.textContent) {
        const cleaned = cleanText(el.textContent);
        if (cleaned) return cleaned;
      }
    }
    return null;
  }

  function getMetaDescription() {
    try {
      // On YouTube SPA navigations, <head> <meta name="description"> often stays pinned to
      // the first loaded video. Read live watch DOM metadata or omit rather than leaking stale text.
      if (hasSpaNavigated && isYoutubeHost()) {
        return getLiveYoutubeDescription();
      }

      const selectors = [
        'meta[name="description"]',
        'meta[property="og:description"]',
        'meta[name="twitter:description"]',
        'meta[itemprop="description"]'
      ];

      for (const sel of selectors) {
        const el = document.querySelector(sel);
        if (el) {
          const cleaned = cleanText(el.getAttribute("content"));
          if (cleaned) return cleaned;
        }
      }
    } catch {
      // Ignore DOM access issues
    }
    return null;
  }

  function reportMeta() {
    const desc = getMetaDescription();
    const title = cleanText(document.title, 150);
    if (!desc && !hasSpaNavigated) return;
    try {
      chrome.runtime.sendMessage({
        action: "page_meta",
        url: window.location.href,
        title,
        description: desc
      });
    } catch {
      // Context might be invalidated on extension reload
    }
  }

  function scheduleSpaReport() {
    if (window.location.href !== initialHref) {
      hasSpaNavigated = true;
    }
    clearTimeout(spaTimer);
    spaTimer = setTimeout(reportMeta, 350);
  }

  // Report once document is ready
  if (document.readyState === "complete" || document.readyState === "interactive") {
    reportMeta();
  } else {
    window.addEventListener("DOMContentLoaded", reportMeta, { once: true });
  }

  // Re-report on YouTube / SPA navigations once title & metadata settle
  window.addEventListener("yt-navigate-finish", () => {
    hasSpaNavigated = true;
    scheduleSpaReport();
  });
  window.addEventListener("popstate", scheduleSpaReport);

  // Allow background script to query directly if needed
  chrome.runtime.onMessage.addListener((req, _sender, sendResponse) => {
    if (req && req.action === "get_meta") {
      sendResponse({ description: getMetaDescription(), title: cleanText(document.title, 150) });
    }
  });
})();

