export interface SessionActivityLike {
  id?: number;
  app_name: string;
  window_title: string;
  start_time: string;
  duration: number;
  source: string;
  url?: string;
  icon_url?: string;
  domain_tag?: string;
  notes?: string;
}

export interface SessionSubEventLike {
  id?: number;
  session_type: string;
  parent_app_name?: string;
  title: string;
  primary_uri?: string;
  icon_url?: string;
  context_tag?: string;
  metadata?: string;
  timestamp: string;
}

export interface TimelineSidebarItem {
  id?: number;
  activityId?: number;
  timestamp: string;
  title: string;
  context: string;
  app: string;
  icon?: string;
  url?: string;
  source: string;
  duration: number;
  notes?: string;
  metadata?: string;
  isActivity: boolean;
}

export interface BuildSessionTimelineOptions {
  activities: SessionActivityLike[];
  subEvents: SessionSubEventLike[];
  fallbackAppName: string;
  fallbackTotalDuration: number;
  endTime?: string;
  isBrowserApp: (appName?: string) => boolean;
  formatCleanTitle: (rawTitle?: string, appName?: string, domainTag?: string, url?: string) => string;
  extractDomain: (url?: string) => string;
}

function normalizeBrowserFamily(name: string): string | null {
  const lower = name.toLowerCase();
  if (lower.includes("chrome") || lower.includes("chromium")) return "chrome";
  if (lower.includes("firefox")) return "firefox";
  if (lower.includes("brave")) return "brave";
  if (lower.includes("edge")) return "edge";
  if (lower.includes("safari")) return "safari";
  if (lower.includes("opera")) return "opera";
  if (lower.includes("arc")) return "arc";
  return null;
}

/**
 * Checks whether a sub-session event (e.g. a Browser tab or Editor file)
 * actually belongs to the given OS activity rather than merely overlapping in time.
 */
export function doesSubEventBelongToActivity(
  sub: Pick<SessionSubEventLike, "session_type" | "parent_app_name">,
  act: Pick<SessionActivityLike, "app_name" | "source">,
  isBrowserApp: (appName?: string) => boolean
): boolean {
  const subType = (sub.session_type || "").toLowerCase();
  const actSource = (act.source || "").toLowerCase();
  const actApp = (act.app_name || "").toLowerCase();
  const subParent = (sub.parent_app_name || "").toLowerCase();

  if (subType === "browser") {
    if (!isBrowserApp(act.app_name) && actSource !== "browser") {
      return false;
    }
    if (!subParent || subParent === "browser") {
      return true;
    }
    const actFamily = normalizeBrowserFamily(actApp);
    const subFamily = normalizeBrowserFamily(subParent);
    if (actFamily && subFamily) {
      return actFamily === subFamily;
    }
    return actApp === subParent || actApp.includes(subParent) || subParent.includes(actApp);
  }

  if (subType === "editor") {
    if (isBrowserApp(act.app_name) || actSource === "browser") {
      return false;
    }
    if (subParent) {
      return actApp === subParent || actApp.includes(subParent) || subParent.includes(actApp);
    }
    return actSource === "editor";
  }

  if (subType && actSource && subType !== actSource) {
    return false;
  }
  if (subParent && actApp) {
    return actApp === subParent || actApp.includes(subParent) || subParent.includes(actApp);
  }
  return true;
}

/**
 * Builds non-overlapping timeline items for the Session drawer.
 * - Matches sub-events strictly by BOTH app/source compatibility and time window.
 * - Never discards an IDE/terminal activity because a background browser event fired during it.
 * - Marks concurrent orphan sub-events (occurring inside another app's focus window) as 0s
 *   reference moments so durations remain truthful and sum cleanly to active focus time.
 */
export function buildSessionTimelineItems(opts: BuildSessionTimelineOptions): TimelineSidebarItem[] {
  const {
    activities,
    subEvents,
    fallbackAppName,
    fallbackTotalDuration,
    endTime,
    isBrowserApp,
    formatCleanTitle,
    extractDomain,
  } = opts;

  const matchedSubKeys = new Set<string>();
  const subKey = (s: SessionSubEventLike, idx: number) =>
    s.id != null ? `id:${s.id}` : `idx:${idx}:${s.timestamp}:${s.title}`;

  const items: TimelineSidebarItem[] = [];

  const sortedActivities = [...activities].sort(
    (a, b) => new Date(a.start_time).getTime() - new Date(b.start_time).getTime()
  );

  const sortedSubEvents = [...subEvents].sort(
    (a, b) => new Date(a.timestamp).getTime() - new Date(b.timestamp).getTime()
  );

  for (const act of sortedActivities) {
    const actStartMs = new Date(act.start_time).getTime();
    const actEndMs = actStartMs + act.duration * 1000;

    // Match sub-events that belong to this app AND occurred during this activity window (+/- 1s slack)
    const actSubsWithKey: Array<{ sub: SessionSubEventLike; key: string }> = [];
    sortedSubEvents.forEach((s, idx) => {
      const k = subKey(s, idx);
      if (matchedSubKeys.has(k)) return;
      if (!doesSubEventBelongToActivity(s, act, isBrowserApp)) return;
      const t = new Date(s.timestamp).getTime();
      if (t >= actStartMs - 1000 && t <= actEndMs + 1000) {
        actSubsWithKey.push({ sub: s, key: k });
      }
    });

    if (actSubsWithKey.length === 0) {
      items.push({
        id: act.id,
        activityId: act.id,
        timestamp: act.start_time,
        title: formatCleanTitle(act.window_title, act.app_name, act.domain_tag, act.url),
        context: act.domain_tag || extractDomain(act.url) || act.app_name,
        app: act.app_name,
        icon: act.icon_url,
        url: act.url,
        source: act.source,
        duration: act.duration,
        notes: act.notes,
        isActivity: true,
      });
    } else {
      actSubsWithKey.forEach(({ key }) => matchedSubKeys.add(key));

      let allocatedSeconds = 0;
      const count = actSubsWithKey.length;

      for (let i = 0; i < count; i++) {
        const sub = actSubsWithKey[i].sub;
        const subStartMs = i === 0
          ? actStartMs
          : new Date(sub.timestamp).getTime();
        const subEndMs = i < count - 1
          ? new Date(actSubsWithKey[i + 1].sub.timestamp).getTime()
          : actEndMs;

        let dur = Math.max(0, Math.round((subEndMs - subStartMs) / 1000));
        if (i === count - 1) {
          dur = Math.max(0, act.duration - allocatedSeconds);
        } else {
          dur = Math.min(dur, Math.max(0, act.duration - allocatedSeconds));
        }
        allocatedSeconds += dur;

        items.push({
          id: sub.id,
          activityId: act.id,
          timestamp: sub.timestamp,
          title: formatCleanTitle(sub.title, sub.parent_app_name || act.app_name || fallbackAppName, sub.context_tag, sub.primary_uri),
          context: sub.context_tag || extractDomain(sub.primary_uri) || sub.parent_app_name || act.app_name || fallbackAppName,
          app: sub.parent_app_name || act.app_name || fallbackAppName,
          icon: sub.icon_url || act.icon_url,
          url: sub.primary_uri,
          source: sub.session_type || "Editor",
          duration: dur,
          notes: i === 0 ? act.notes : undefined,
          metadata: sub.metadata,
          isActivity: false,
        });
      }
    }
  }

  // Handle any orphan sub-events not enclosed in a matching-app activity window
  const orphanSubs = sortedSubEvents.filter((s, idx) => !matchedSubKeys.has(subKey(s, idx)));
  if (orphanSubs.length > 0) {
    const existingActivityKeys = new Set(
      items.map((it) => `${it.title.toLowerCase()}|${(it.url || "").toLowerCase()}`)
    );

    let allocatedOrphanSeconds = 0;
    const activityDurationSum = items.reduce((acc, it) => acc + it.duration, 0);
    const totalAvailable = fallbackTotalDuration > 0
      ? Math.max(0, fallbackTotalDuration - activityDurationSum)
      : orphanSubs.length * 60;

    for (let i = 0; i < orphanSubs.length; i++) {
      const sub = orphanSubs[i];
      const cleanedSubTitle = formatCleanTitle(
        sub.title,
        sub.parent_app_name || fallbackAppName,
        sub.context_tag,
        sub.primary_uri
      );

      // Skip exact duplicates of an activity row already shown
      const dedupKey = `${cleanedSubTitle.toLowerCase()}|${(sub.primary_uri || "").toLowerCase()}`;
      if (existingActivityKeys.has(dedupKey)) {
        continue;
      }

      const subStartMs = new Date(sub.timestamp).getTime();

      // If this timestamp falls inside an existing OS activity of another app,
      // treat it as a concurrent reference moment (0s) rather than inventing overlapping focus minutes.
      const coveredByOtherActivity = sortedActivities.some((act) => {
        const aStart = new Date(act.start_time).getTime();
        const aEnd = aStart + act.duration * 1000;
        return subStartMs >= aStart && subStartMs <= aEnd;
      });

      let dur = 0;
      if (!coveredByOtherActivity && totalAvailable > allocatedOrphanSeconds) {
        const allNextTimes: number[] = [];
        if (i < orphanSubs.length - 1) {
          allNextTimes.push(new Date(orphanSubs[i + 1].timestamp).getTime());
        }
        for (const act of sortedActivities) {
          const aS = new Date(act.start_time).getTime();
          if (aS > subStartMs) allNextTimes.push(aS);
        }
        if (endTime) {
          allNextTimes.push(new Date(endTime).getTime());
        }

        const nextTimeMs = allNextTimes.length > 0
          ? Math.min(...allNextTimes)
          : (subStartMs + 60000);

        dur = Math.max(1, Math.round((nextTimeMs - subStartMs) / 1000));
        dur = Math.min(dur, Math.max(0, totalAvailable - allocatedOrphanSeconds));
        allocatedOrphanSeconds += dur;
      }

      items.push({
        id: sub.id,
        timestamp: sub.timestamp,
        title: cleanedSubTitle,
        context: sub.context_tag || extractDomain(sub.primary_uri) || sub.parent_app_name || fallbackAppName,
        app: sub.parent_app_name || fallbackAppName,
        icon: sub.icon_url,
        url: sub.primary_uri,
        source: sub.session_type || "SubSession",
        duration: dur,
        notes: undefined,
        metadata: sub.metadata,
        isActivity: false,
      });
    }
  }

  const sorted = items.sort((a, b) => new Date(a.timestamp).getTime() - new Date(b.timestamp).getTime());

  // Consolidate consecutive items with identical title, app, and context
  const consolidatedItems: TimelineSidebarItem[] = [];
  for (const item of sorted) {
    const prev = consolidatedItems[consolidatedItems.length - 1];
    if (prev && prev.title === item.title && prev.app === item.app && prev.context === item.context) {
      prev.duration += item.duration;
      if (!prev.notes && item.notes) prev.notes = item.notes;
      if (!prev.metadata && item.metadata) prev.metadata = item.metadata;
    } else {
      consolidatedItems.push({ ...item });
    }
  }

  return consolidatedItems;
}
