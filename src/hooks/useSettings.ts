import { useState, useEffect, useCallback, useRef } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { logger } from "../utils/logger";
import { handleVaultErrorSignal, isVaultBusyError, isVaultBusyOrLockedError } from "../utils/vaultErrors";
import {
  enable as enableAutostart,
  disable as disableAutostart,
  isEnabled as isAutostartActive,
} from "@tauri-apps/plugin-autostart";
import { ExclusionEntry, PurgePreview, PurgeReport, JournalEntry } from "../types";

export type ThemePreference = "system" | "dark" | "light";

export function useSettings() {
  // Theme preference ("system" follows OS prefers-color-scheme)
  const [theme, setTheme] = useState<ThemePreference>(() => {
    const saved = localStorage.getItem("theme");
    if (saved === "system" || saved === "dark" || saved === "light") return saved;
    return "system";
  });

  const [systemPrefersDark, setSystemPrefersDark] = useState<boolean>(() =>
    typeof window !== "undefined" ? window.matchMedia("(prefers-color-scheme: dark)").matches : false
  );

  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = (e: MediaQueryListEvent) => setSystemPrefersDark(e.matches);
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, []);

  const resolvedTheme: "dark" | "light" =
    theme === "system" ? (systemPrefersDark ? "dark" : "light") : theme;

  // Incognito & Tracking
  const [isIncognito, setIsIncognito] = useState(false);
  const [trackingActive, setTrackingActive] = useState(true);

  // Excluded domains & unattached notes
  const [excludedDomains, setExcludedDomains] = useState<ExclusionEntry[]>([]);
  const [unattachedNotes, setUnattachedNotes] = useState<JournalEntry[]>([]);

  // Settings panel visibility
  const [showSettings, setShowSettings] = useState(false);

  // Unified AI mode: "local" | "cloud" | "off"
  const [aiMode, setAiModeState] = useState<"local" | "cloud" | "off">("local");
  const [cloudProvider, setCloudProvider] = useState<"gemini" | "groq" | "openai" | "openrouter" | "custom">("groq");
  const [cloudApiKey, setCloudApiKey] = useState("");
  const [cloudBaseUrl, setCloudBaseUrl] = useState("https://api.groq.com/openai/v1");
  const [cloudModel, setCloudModel] = useState("llama-3.3-70b-versatile");
  const [cloudDisclosureAccepted, setCloudDisclosureAccepted] = useState(false);
  const [hasCompletedAiSetup, setHasCompletedAiSetup] = useState(false);

  // Ollama configuration & AI availability
  const [ollamaUrl, setOllamaUrl] = useState("http://localhost:11434");
  const [ollamaModel, setOllamaModel] = useState("llama3.2");
  const [isAiAvailable, setIsAiAvailable] = useState<boolean>(false);
  const [aiProcessingMode, setAiProcessingMode] = useState<"on_demand" | "continuous">("on_demand");
  const [hasSeenOnDemandNotice, setHasSeenOnDemandNotice] = useState<boolean>(true);

  const checkAiAvailability = useCallback(async (urlToCheck?: string): Promise<boolean> => {
    if (aiMode === "off") {
      setIsAiAvailable(false);
      return false;
    }
    if (aiMode === "cloud") {
      const available = Boolean(cloudApiKey && cloudApiKey.trim().length > 0 && cloudDisclosureAccepted);
      setIsAiAvailable(available);
      return available;
    }
    const targetUrl = urlToCheck !== undefined ? urlToCheck : ollamaUrl;
    if (!targetUrl || targetUrl === "disabled" || targetUrl === "false") {
      setIsAiAvailable(false);
      return false;
    }
    const cleanUrl = targetUrl.replace(/\/$/, "");
    let timeoutId: ReturnType<typeof setTimeout> | undefined;
    try {
      const controller = new AbortController();
      timeoutId = setTimeout(() => controller.abort(), 2000);
      const res = await fetch(`${cleanUrl}/api/version`, { signal: controller.signal });
      const ok = res.ok;
      setIsAiAvailable(ok);
      return ok;
    } catch {
      setIsAiAvailable(false);
      return false;
    } finally {
      if (timeoutId) {
        clearTimeout(timeoutId);
      }
    }
  }, [aiMode, cloudApiKey, cloudDisclosureAccepted, ollamaUrl]);

  // DB Log Threshold & Windows configurations
  const [minLogDuration, setMinLogDurationState] = useState(60);
  const [minSubSessionDuration, setMinSubSessionDurationState] = useState(60);
  const [isAutostartEnabled, setIsAutostartEnabled] = useState(false);
  const [minimizeToTrayOnClose, setMinimizeToTrayOnClose] = useState(true);
  const closeActionInFlightRef = useRef(false);

  // Excluded domains callbacks
  const loadExcludedDomains = useCallback(async () => {
    try {
      const list = await invoke<ExclusionEntry[]>("get_excluded_domains");
      setExcludedDomains(list);
    } catch (e) {
      if (handleVaultErrorSignal(e)) return;
      if (!isVaultBusyOrLockedError(e)) {
        logger.error("useSettings", "load_excluded_domains_failed");
      }
    }
  }, []);

  const loadUnattachedNotes = useCallback(async () => {
    try {
      const notes = await invoke<JournalEntry[]>("get_unattached_journal_notes");
      setUnattachedNotes(notes);
    } catch (e) {
      if (handleVaultErrorSignal(e)) return;
      if (!isVaultBusyOrLockedError(e)) {
        logger.error("useSettings", "load_unattached_notes_failed");
      }
    }
  }, []);

  const previewDomainPurge = useCallback(async (domain: string, includeSubdomains: boolean): Promise<PurgePreview> => {
    return await invoke<PurgePreview>("preview_domain_purge", { domain, includeSubdomains });
  }, []);

  const addExcludedDomain = useCallback(async (domain: string, includeSubdomains: boolean, purgeHistory: boolean): Promise<PurgeReport> => {
    const report = await invoke<PurgeReport>("add_excluded_domain", { domain, includeSubdomains, purgeHistory });
    await loadExcludedDomains();
    await loadUnattachedNotes();
    return report;
  }, [loadExcludedDomains, loadUnattachedNotes]);

  const removeExcludedDomain = useCallback(async (domain: string): Promise<void> => {
    await invoke("remove_excluded_domain", { domain });
    await loadExcludedDomains();
  }, [loadExcludedDomains]);

  // Apply resolved theme attribute/class and persist user preference
  useEffect(() => {
    document.documentElement.setAttribute("data-theme", resolvedTheme);
    document.documentElement.classList.toggle("dark", resolvedTheme === "dark");
    localStorage.setItem("theme", theme);
  }, [theme, resolvedTheme]);

  // Load configuration settings on mount
  useEffect(() => {
    let busyRetryTimer: ReturnType<typeof setTimeout> | null = null;
    let cancelled = false;
    const loadSettings = async () => {
      try {
        await loadExcludedDomains();
        await loadUnattachedNotes();

        const rawAiProvider = await invoke<string>("get_db_setting", { key: "ai_provider" });
        if (rawAiProvider === "cloud") {
          setAiModeState("cloud");
        } else if (rawAiProvider === "off" || rawAiProvider === "disabled") {
          setAiModeState("off");
        } else {
          setAiModeState("local");
        }

        const rawCloudProvider = await invoke<string>("get_db_setting", { key: "cloud_provider" });
        if (rawCloudProvider === "gemini" || rawCloudProvider === "openai" || rawCloudProvider === "openrouter" || rawCloudProvider === "custom" || rawCloudProvider === "groq") {
          setCloudProvider(rawCloudProvider);
        }

        const rawCloudKey = await invoke<string>("get_db_setting", { key: "cloud_api_key" });
        setCloudApiKey(rawCloudKey || "");

        const rawCloudUrl = await invoke<string>("get_db_setting", { key: "cloud_base_url" });
        if (rawCloudUrl && rawCloudUrl !== "false" && rawCloudUrl.trim() !== "") {
          setCloudBaseUrl(rawCloudUrl);
        }

        const rawCloudModel = await invoke<string>("get_db_setting", { key: "cloud_model" });
        if (rawCloudModel && rawCloudModel !== "false" && rawCloudModel.trim() !== "") {
          setCloudModel(rawCloudModel);
        }

        const rawDisclosure = await invoke<string>("get_db_setting", { key: "cloud_disclosure_accepted" });
        setCloudDisclosureAccepted(rawDisclosure === "true");

        const rawSetup = await invoke<string>("get_db_setting", { key: "ai_setup_completed" });
        setHasCompletedAiSetup(rawSetup === "true");

        const rawUrl = await invoke<string>("get_db_setting", { key: "ollama_url" });
        let effectiveUrl = "http://localhost:11434";
        if (rawUrl === "disabled") {
          effectiveUrl = "";
          setOllamaUrl("");
        } else if (rawUrl && rawUrl !== "false" && rawUrl.trim() !== "") {
          let trimmedUrl = rawUrl.trim();
          if (!trimmedUrl.startsWith("http://") && !trimmedUrl.startsWith("https://")) {
            trimmedUrl = "http://" + trimmedUrl;
          }
          effectiveUrl = trimmedUrl;
          setOllamaUrl(trimmedUrl);
        } else {
          setOllamaUrl("http://localhost:11434");
        }
        if (rawAiProvider === "cloud") {
          setIsAiAvailable(Boolean(rawCloudKey && rawCloudKey.trim().length > 0 && rawDisclosure === "true"));
        } else if (rawAiProvider === "off" || rawAiProvider === "disabled") {
          setIsAiAvailable(false);
        } else {
          checkAiAvailability(effectiveUrl);
        }

        const model = await invoke<string>("get_db_setting", { key: "ollama_model" });
        if (model === "disabled") {
          setOllamaModel("");
        } else if (model && model !== "false" && model.trim() !== "") {
          setOllamaModel(model);
        } else {
          setOllamaModel("llama3.2");
        }

        const mode = await invoke<string>("get_db_setting", { key: "ai_processing_mode" });
        if (mode === "continuous" || mode === "on_demand") {
          setAiProcessingMode(mode);
        } else {
          setAiProcessingMode("on_demand");
        }

        const noticeSeen = await invoke<string>("get_db_setting", { key: "has_seen_on_demand_notice" });
        setHasSeenOnDemandNotice(noticeSeen === "true");

        const minLogDurationStr = await invoke<string>("get_db_setting", { key: "min_log_duration" });
        if (minLogDurationStr && minLogDurationStr !== "false" && minLogDurationStr.trim() !== "") {
          const parsed = parseInt(minLogDurationStr, 10);
          if (!isNaN(parsed)) setMinLogDurationState(Math.max(60, parsed));
        }

        const minSubSessionDurationStr = await invoke<string>("get_db_setting", { key: "min_sub_session_duration" });
        if (minSubSessionDurationStr && minSubSessionDurationStr !== "false" && minSubSessionDurationStr.trim() !== "") {
          const parsed = parseInt(minSubSessionDurationStr, 10);
          if (!isNaN(parsed)) setMinSubSessionDurationState(Math.max(0, parsed));
        }

        const closeAction = await invoke<string>("get_db_setting", { key: "close_action" });
        setMinimizeToTrayOnClose(closeAction.trim().toLowerCase() !== "quit");

        try {
          const autostartActive = await isAutostartActive();
          setIsAutostartEnabled(autostartActive);
        } catch (autostartErr) {
          logger.error("useSettings", "autostart_plugin_error");
        }

        const active = await invoke<boolean>("is_tracking_active");
        setTrackingActive(active);
      } catch (e) {
        if (handleVaultErrorSignal(e)) return;
        if (isVaultBusyError(e)) {
          if (!cancelled) {
            busyRetryTimer = setTimeout(loadSettings, 750);
          }
          return;
        }
        if (!isVaultBusyOrLockedError(e)) {
          logger.error("useSettings", "load_settings_failed");
        }
      }
    };
    loadSettings();

    // Subscribe to system tray status updates
    const unlistenIncognito = listen<boolean>("incognito-changed", (event) => {
      setIsIncognito(event.payload);
    });
    const unlistenTracking = listen<boolean>("tracking-changed", (event) => {
      setTrackingActive(event.payload);
    });
    const unlistenExcluded = listen("excluded-domains-changed", () => {
      loadExcludedDomains();
      loadUnattachedNotes();
    });

    return () => {
      cancelled = true;
      if (busyRetryTimer) clearTimeout(busyRetryTimer);
      unlistenIncognito.then(fn => fn());
      unlistenTracking.then(fn => fn());
      unlistenExcluded.then(fn => fn());
    };
  }, [loadExcludedDomains, loadUnattachedNotes]);

  const updateMinLogDuration = async (duration: number) => {
    const clamped = Math.max(60, duration);
    setMinLogDurationState(clamped);
    try {
      await invoke("set_db_setting", { key: "min_log_duration", value: String(clamped) });
    } catch (e) {
      logger.error("useSettings", "save_min_log_duration_failed");
    }
  };

  const updateMinSubSessionDuration = async (duration: number) => {
    const clamped = Math.max(0, duration);
    setMinSubSessionDurationState(clamped);
    try {
      await invoke("set_db_setting", { key: "min_sub_session_duration", value: String(clamped) });
    } catch (e) {
      logger.error("useSettings", "save_min_sub_session_duration_failed");
    }
  };

  const toggleAutostart = async () => {
    const nextState = !isAutostartEnabled;
    setIsAutostartEnabled(nextState);
    try {
      if (nextState) {
        await enableAutostart();
        // auto-launch 0.5.0 writes the Registry Run value without quoting the exe
        // path, which causes silent launch failure when the path contains spaces.
        // This rewrites the entry with a properly quoted path.
        try {
          await invoke("fix_autostart_registry_path");
        } catch (fixErr) {
          logger.error("useSettings", "fix_autostart_registry_failed");
        }
      } else {
        await disableAutostart();
      }
    } catch (e) {
      logger.error("useSettings", "toggle_autostart_failed");
      setIsAutostartEnabled(!nextState);
      throw e;
    }
  };

  const toggleMinimizeToTrayOnClose = async () => {
    if (closeActionInFlightRef.current) return;
    closeActionInFlightRef.current = true;
    const next = !minimizeToTrayOnClose;
    setMinimizeToTrayOnClose(next);
    try {
      await invoke("set_db_setting", {
        key: "close_action",
        value: next ? "tray" : "quit",
      });
    } catch (e) {
      setMinimizeToTrayOnClose(!next);
      if (!handleVaultErrorSignal(e)) {
        logger.error("useSettings", "save_close_action_failed");
      }
      throw e;
    } finally {
      closeActionInFlightRef.current = false;
    }
  };

  const updateOllamaUrl = async (url: string) => {
    let sanitizedUrl = url.trim();
    if (sanitizedUrl === "" || sanitizedUrl === "false" || sanitizedUrl === "null" || sanitizedUrl === "disabled") {
      sanitizedUrl = "disabled";
    } else if (!sanitizedUrl.startsWith("http://") && !sanitizedUrl.startsWith("https://")) {
      sanitizedUrl = "http://" + sanitizedUrl;
    }
    const finalUrl = sanitizedUrl === "disabled" ? "" : sanitizedUrl;
    setOllamaUrl(finalUrl);
    checkAiAvailability(finalUrl);
    try {
      await invoke("set_db_setting", { key: "ollama_url", value: sanitizedUrl });
    } catch {
      logger.error("useSettings", "save_ollama_url_failed");
    }
  };

  const updateOllamaModel = async (model: string) => {
    const sanitizedModel = model.trim() === "" || model.trim() === "false" || model.trim() === "null" || model.trim() === "disabled" ? "disabled" : model.trim();
    setOllamaModel(model);
    try {
      await invoke("set_db_setting", { key: "ollama_model", value: sanitizedModel });
    } catch {
      logger.error("useSettings", "save_ollama_model_failed");
    }
  };

  // Re-verify AI availability & refresh domain rules when user returns to the window
  useEffect(() => {
    const handleRecheck = () => {
      if (document.visibilityState === "visible") {
        checkAiAvailability();
        loadExcludedDomains();
        loadUnattachedNotes();
      }
    };
    window.addEventListener("focus", handleRecheck);
    document.addEventListener("visibilitychange", handleRecheck);
    return () => {
      window.removeEventListener("focus", handleRecheck);
      document.removeEventListener("visibilitychange", handleRecheck);
    };
  }, [checkAiAvailability, loadExcludedDomains, loadUnattachedNotes]);

  const handleToggleIncognito = async () => {
    try {
      const newState = await invoke<boolean>("toggle_incognito");
      setIsIncognito(newState);
    } catch (e) {
      logger.error("useSettings", "toggle_incognito_failed");
    }
  };

  const handleToggleTracking = async () => {
    try {
      const newState = await invoke<boolean>("toggle_tracking");
      setTrackingActive(newState);
    } catch (e) {
      logger.error("useSettings", "toggle_tracking_failed");
    }
  };

  const updateAiProcessingMode = async (mode: "on_demand" | "continuous") => {
    setAiProcessingMode(mode);
    try {
      await invoke("set_db_setting", { key: "ai_processing_mode", value: mode });
    } catch (e) {
      logger.error("useSettings", "update_ai_processing_mode_failed");
    }
  };

  const updateAiMode = async (mode: "local" | "cloud" | "off") => {
    setAiModeState(mode);
    try {
      await invoke("set_db_setting", { key: "ai_provider", value: mode });
      await invoke("set_db_setting", { key: "ai_setup_completed", value: "true" });
      setHasCompletedAiSetup(true);
    } catch (e) {
      logger.error("useSettings", "update_ai_provider_failed");
    }
  };

  const saveCloudConfig = async (
    provider: "gemini" | "groq" | "openai" | "openrouter" | "custom",
    apiKey: string,
    baseUrl: string,
    model: string
  ) => {
    setCloudProvider(provider);
    setCloudApiKey(apiKey);
    setCloudBaseUrl(baseUrl);
    setCloudModel(model);
    setCloudDisclosureAccepted(true);
    setAiModeState("cloud");
    setHasCompletedAiSetup(true);

    try {
      await invoke("set_db_setting", { key: "ai_provider", value: "cloud" });
      await invoke("set_db_setting", { key: "cloud_provider", value: provider });
      await invoke("set_db_setting", { key: "cloud_api_key", value: apiKey });
      await invoke("set_db_setting", { key: "cloud_base_url", value: baseUrl });
      await invoke("set_db_setting", { key: "cloud_model", value: model });
      await invoke("set_db_setting", { key: "cloud_disclosure_accepted", value: "true" });
      await invoke("set_db_setting", { key: "ai_setup_completed", value: "true" });
    } catch (e) {
      logger.error("useSettings", "save_cloud_config_failed");
    }
  };

  const revokeCloudAccess = async () => {
    setCloudApiKey("");
    setCloudDisclosureAccepted(false);
    setAiModeState("off");
    try {
      await invoke("clear_cloud_ai_key");
    } catch (e) {
      logger.error("useSettings", "clear_cloud_ai_key_failed");
    }
  };

  const dismissOnDemandNotice = async () => {
    setHasSeenOnDemandNotice(true);
    try {
      await invoke("set_db_setting", { key: "has_seen_on_demand_notice", value: "true" });
    } catch (e) {
      logger.error("useSettings", "dismiss_on_demand_notice_failed");
    }
  };

  const clearSettingsCache = useCallback(() => {
    setCloudApiKey("");
    setExcludedDomains([]);
    setUnattachedNotes([]);
    setShowSettings(false);
  }, []);

  return {
    theme,
    resolvedTheme,
    setTheme,
    isIncognito,
    setIsIncognito,
    trackingActive,
    setTrackingActive,
    showSettings,
    setShowSettings,
    aiMode,
    updateAiMode,
    cloudProvider,
    setCloudProvider,
    cloudApiKey,
    setCloudApiKey,
    cloudBaseUrl,
    setCloudBaseUrl,
    cloudModel,
    setCloudModel,
    cloudDisclosureAccepted,
    hasCompletedAiSetup,
    saveCloudConfig,
    revokeCloudAccess,
    ollamaUrl,
    ollamaModel,
    isAiAvailable,
    setIsAiAvailable,
    aiProcessingMode,
    updateAiProcessingMode,
    hasSeenOnDemandNotice,
    dismissOnDemandNotice,
    checkAiAvailability,
    updateOllamaUrl,
    updateOllamaModel,
    minLogDuration,
    updateMinLogDuration,
    minSubSessionDuration,
    updateMinSubSessionDuration,
    isAutostartEnabled,
    toggleAutostart,
    minimizeToTrayOnClose,
    toggleMinimizeToTrayOnClose,
    handleToggleIncognito,
    handleToggleTracking,
    excludedDomains,
    unattachedNotes,
    loadExcludedDomains,
    loadUnattachedNotes,
    previewDomainPurge,
    addExcludedDomain,
    removeExcludedDomain,
    clearSettingsCache,
  };
}
