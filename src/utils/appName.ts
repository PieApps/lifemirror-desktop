export function formatAppDisplayName(raw?: string): string {
  const trimmed = (raw || "").trim();
  if (!trimmed) return "";
  if (/\s/.test(trimmed)) return trimmed;

  const titleCase = (token: string) =>
    token
      .split(/[-_]+/)
      .filter(Boolean)
      .map((part) => part.charAt(0).toUpperCase() + part.slice(1).toLowerCase())
      .join(" ");

  // Windows executable suffix (e.g. "thunderbird.exe", "Code.exe")
  if (/\.exe$/i.test(trimmed) && trimmed.length > 4) {
    const stem = trimmed.slice(0, -4);
    return stem === stem.toLowerCase() ? titleCase(stem) : stem;
  }

  // Ubuntu Snap duplication (e.g. "thunderbird_thunderbird", "signal-desktop_signal-desktop")
  const underscoreIdx = trimmed.indexOf("_");
  if (underscoreIdx > 0) {
    const left = trimmed.slice(0, underscoreIdx);
    const right = trimmed.slice(underscoreIdx + 1);
    if (left.toLowerCase() === right.toLowerCase()) {
      return titleCase(left);
    }
  }

  // Flatpak / reverse-DNS app IDs (e.g. "org.mozilla.thunderbird", "com.spotify.Client")
  const parts = trimmed.split(".");
  if (parts.length >= 3 && /^(org|com|net|io|app|dev|me|de|fr|uk)$/i.test(parts[0])) {
    const last = parts[parts.length - 1];
    const candidate = /^(client|desktop|app|gui)$/i.test(last) ? parts[parts.length - 2] : last;
    if (candidate) {
      return candidate === candidate.toLowerCase() ? titleCase(candidate) : candidate;
    }
  }

  return trimmed;
}
