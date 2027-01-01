import React from "react";
import { createPortal } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { getVersion } from "@tauri-apps/api/app";
import { Settings, Shield, Sliders, Power, AlertCircle, X, Plus, Target, ShieldAlert, CheckCircle, XCircle, Loader2, Tag, Trash2, LifeBuoy, Heart, Globe, ExternalLink, Copy, Check, Sparkles, Smartphone, Ban, FileText, Cpu, Cloud, Eye, EyeOff, BookOpen, FolderOpen, ChevronDown, ChevronUp, RefreshCw, Volume2, Clock, Monitor, Sun, Moon, Minimize2 } from "lucide-react";
import { sound } from "../utils/sound";
import type { ThemePreference } from "../hooks/useSettings";
import { CloudPrivacyDisclosureModal } from "./CloudPrivacyDisclosureModal";
import { ConfirmModal } from "./ConfirmModal";
import { CATEGORIES, ActivityCategory, getCategoryOverrides, saveCategoryOverrides, CategoryOverrides } from "../utils/categoryMapper";
import { ExclusionEntry, PurgePreview, PurgeReport, JournalEntry } from "../types";
import { normalizeDomain } from "../utils/domainRules";
import { logger } from "../utils/logger";

type SettingsTab = "general" | "focus" | "ai" | "about";

interface ToggleSwitchProps {
  checked: boolean;
  onChange: () => void;
  label: string;
  accent?: "violet" | "amber";
}

const ToggleSwitch: React.FC<ToggleSwitchProps> = ({
  checked,
  onChange,
  label,
  accent = "violet",
}) => (
  <button
    type="button"
    role="switch"
    aria-checked={checked}
    aria-label={label}
    onClick={onChange}
    className={`relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-violet-500 ${
      checked
        ? accent === "amber"
          ? "bg-amber-500"
          : "bg-violet-600"
        : "bg-zinc-400 dark:bg-zinc-800"
    }`}
  >
    <span
      className={`inline-block h-4 w-4 transform rounded-full bg-white transition-transform ${
        checked ? "translate-x-6" : "translate-x-1"
      }`}
    />
  </button>
);

interface SettingsPanelProps {
  theme?: ThemePreference;
  setTheme?: (theme: ThemePreference) => void;
  isIncognito: boolean;
  onToggleIncognito?: () => void;
  aiUrl: string;
  setAiUrl: (url: string) => void;
  aiModel: string;
  setAiModel: (model: string) => void;
  aiProcessingMode?: "on_demand" | "continuous";
  setAiProcessingMode?: (mode: "on_demand" | "continuous") => void;
  trackingActive: boolean;
  setTrackingActive?: (active: boolean) => void;
  minLogDuration: number;
  setMinLogDuration: (duration: number) => void;
  minSubSessionDuration: number;
  updateMinSubSessionDuration: (duration: number) => void;
  isAutostartEnabled: boolean;
  toggleAutostart: () => Promise<void>;
  minimizeToTrayOnClose?: boolean;
  onToggleMinimizeToTrayOnClose?: () => void | Promise<void>;
  onSupportClick?: () => void;
  onDonateClick?: () => void;
  initialTab?: SettingsTab;
  onClose?: () => void;
  onAiConnectionTested?: (connected: boolean) => void;
  excludedDomains?: ExclusionEntry[];
  unattachedNotes?: JournalEntry[];
  onAddExcludedDomain?: (domain: string, includeSubdomains: boolean, purgeHistory: boolean) => Promise<PurgeReport>;
  onRemoveExcludedDomain?: (domain: string) => Promise<void>;
  onPreviewPurge?: (domain: string, includeSubdomains: boolean) => Promise<PurgePreview>;
  onRefreshUnattachedNotes?: () => Promise<void>;
  aiMode?: "local" | "cloud" | "off";
  onUpdateAiMode?: (mode: "local" | "cloud" | "off") => Promise<void>;
  cloudProvider?: "gemini" | "groq" | "openai" | "openrouter" | "custom";
  cloudApiKey?: string;
  cloudBaseUrl?: string;
  cloudModel?: string;
  cloudDisclosureAccepted?: boolean;
  onSaveCloudConfig?: (provider: "gemini" | "groq" | "openai" | "openrouter" | "custom", apiKey: string, baseUrl: string, model: string) => Promise<void>;
  onRevokeCloudAccess?: () => Promise<void>;
  activeIntention?: string;
}

export const SettingsPanel: React.FC<SettingsPanelProps> = ({
  theme = "system",
  setTheme,
  isIncognito,
  aiUrl,
  setAiUrl,
  aiModel,
  setAiModel,
  aiProcessingMode = "on_demand",
  setAiProcessingMode,
  trackingActive,
  minLogDuration,
  setMinLogDuration,
  minSubSessionDuration,
  updateMinSubSessionDuration,
  isAutostartEnabled,
  toggleAutostart,
  minimizeToTrayOnClose = true,
  onToggleMinimizeToTrayOnClose,
  onSupportClick,
  onDonateClick,
  initialTab = "general",
  onClose,
  onAiConnectionTested,
  excludedDomains,
  unattachedNotes,
  onAddExcludedDomain,
  onRemoveExcludedDomain,
  onPreviewPurge,
  onRefreshUnattachedNotes,
  aiMode = "local",
  onUpdateAiMode,
  cloudProvider = "groq",
  cloudApiKey = "",
  cloudBaseUrl = "https://api.groq.com/openai/v1",
  cloudModel = "llama-3.3-70b-versatile",
  onSaveCloudConfig,
  onRevokeCloudAccess,
  activeIntention = "",
}) => {
  const [activeTab, setActiveTab] = React.useState<SettingsTab>(initialTab);
  const [soundEnabled, setSoundEnabled] = React.useState<boolean>(sound.getEnabled());

  React.useEffect(() => {
    if (initialTab) {
      setActiveTab(initialTab);
    }
  }, [initialTab]);
  const [autostartError, setAutostartError] = React.useState<string | null>(null);
  const [closeActionError, setCloseActionError] = React.useState<string | null>(null);
  const [inputValue, setInputValue] = React.useState(String(minLogDuration));
  const [subSessionInputValue, setSubSessionInputValue] = React.useState(String(minSubSessionDuration));
  const [distractionRules, setDistractionRules] = React.useState<Array<{id: number, rule_type: string, value: string, is_active: boolean}>>([]);
  const [newRuleValue, setNewRuleValue] = React.useState("");
  const [requireIntention, setRequireIntention] = React.useState<boolean>(true);
  const [allowGoalKeywords, setAllowGoalKeywords] = React.useState<boolean>(true);

  // Domain Exclusion states
  const [localExcludedDomains, setLocalExcludedDomains] = React.useState<ExclusionEntry[]>(excludedDomains || []);
  const [localUnattachedNotes, setLocalUnattachedNotes] = React.useState<JournalEntry[]>(unattachedNotes || []);
  const [domainInput, setDomainInput] = React.useState("");
  const [includeSubdomains, setIncludeSubdomains] = React.useState(true);
  const [domainInputError, setDomainInputError] = React.useState<string | null>(null);

  // Modal & purge flow state
  const [purgeModalOpen, setPurgeModalOpen] = React.useState(false);
  const [pendingDomain, setPendingDomain] = React.useState("");
  const [pendingIncludeSubdomains, setPendingIncludeSubdomains] = React.useState(true);
  const [purgePreview, setPurgePreview] = React.useState<PurgePreview | null>(null);
  const [purgeExistingHistory, setPurgeExistingHistory] = React.useState(true);
  const [isPurging, setIsPurging] = React.useState(false);
  const [purgeReportToast, setPurgeReportToast] = React.useState<PurgeReport | null>(null);
  const [notesModalOpen, setNotesModalOpen] = React.useState(false);
  const [copiedNoteId, setCopiedNoteId] = React.useState<number | null>(null);

  // Cloud AI & Mode states
  const [selectedAiMode, setSelectedAiMode] = React.useState<"local" | "cloud" | "off">(aiMode);
  const [localCloudProvider, setLocalCloudProvider] = React.useState<"gemini" | "groq" | "openai" | "openrouter" | "custom">(cloudProvider);

  // Knowledge Vault states
  const [vaultPathInput, setVaultPathInput] = React.useState("");
  const [isSavingVaultPath, setIsSavingVaultPath] = React.useState(false);
  const [vaultSaveMessage, setVaultSaveMessage] = React.useState<string | null>(null);
  const [isClearVaultModalOpen, setIsClearVaultModalOpen] = React.useState(false);
  const [isClearingVault, setIsClearingVault] = React.useState(false);

  const handleClearVault = async () => {
    setIsClearingVault(true);
    try {
      const archiveRel = await invoke<string>("clear_and_archive_vault");
      setVaultSaveMessage(`Notes folder archived to ${archiveRel} and reset.`);
      setTimeout(() => setVaultSaveMessage(null), 5000);
      setIsClearVaultModalOpen(false);
    } catch (err) {
      logger.error("SettingsPanel", "clear_vault_failed");
    } finally {
      setIsClearingVault(false);
    }
  };

  React.useEffect(() => {
    invoke<string>("get_vault_directory")
      .then((p) => setVaultPathInput(p))
      .catch(() => logger.error("SettingsPanel", "get_vault_dir_failed"));
  }, []);

  const handleSaveVaultPath = async () => {
    setIsSavingVaultPath(true);
    setVaultSaveMessage(null);
    try {
      const saved = await invoke<string>("set_vault_directory", { path: vaultPathInput });
      setVaultPathInput(saved);
      setVaultSaveMessage("Notes folder updated.");
      setTimeout(() => setVaultSaveMessage(null), 3000);
    } catch (err) {
      logger.error("SettingsPanel", "set_vault_dir_failed");
      setVaultSaveMessage("Failed to update notes folder path.");
    } finally {
      setIsSavingVaultPath(false);
    }
  };

  const handleOpenVaultFolder = async () => {
    try {
      await invoke("open_system_path", { path: vaultPathInput });
    } catch (err) {
      logger.error("SettingsPanel", "open_vault_folder_failed");
    }
  };

  const handleResetVaultPath = async () => {
    try {
      const def = await invoke<string>("set_vault_directory", { path: "" });
      setVaultPathInput(def);
      setVaultSaveMessage("Reset to default location.");
      setTimeout(() => setVaultSaveMessage(null), 3000);
    } catch (err) {
      logger.error("SettingsPanel", "reset_vault_dir_failed");
    }
  };
  const [localCloudKey, setLocalCloudKey] = React.useState(cloudApiKey);
  const [showCloudKey, setShowCloudKey] = React.useState(false);
  const [localCloudUrl, setLocalCloudUrl] = React.useState(cloudBaseUrl);
  const [localCloudModel, setLocalCloudModel] = React.useState(cloudModel);
  const [showDisclosureModal, setShowDisclosureModal] = React.useState(false);
  const [showTradeoffsModal, setShowTradeoffsModal] = React.useState(false);
  const [cloudTestStatus, setCloudTestStatus] = React.useState<"idle" | "success" | "error">("idle");
  const [cloudTestMessage, setCloudTestMessage] = React.useState("");
  const [installedOllamaModels, setInstalledOllamaModels] = React.useState<string[]>([]);
  const [loadingOllamaModels, setLoadingOllamaModels] = React.useState(false);
  const [copiedOllamaCmd, setCopiedOllamaCmd] = React.useState(false);
  const [isSavingCloud, setIsSavingCloud] = React.useState(false);
  const tabRefs = React.useRef<Record<SettingsTab, HTMLButtonElement | null>>({
    general: null,
    focus: null,
    ai: null,
    about: null,
  });

  React.useEffect(() => {
    setSelectedAiMode(aiMode);
  }, [aiMode]);

  React.useEffect(() => {
    setLocalCloudProvider(cloudProvider);
  }, [cloudProvider]);

  React.useEffect(() => {
    setLocalCloudKey(cloudApiKey);
  }, [cloudApiKey]);

  React.useEffect(() => {
    setLocalCloudUrl(cloudBaseUrl);
  }, [cloudBaseUrl]);

  React.useEffect(() => {
    setLocalCloudModel(cloudModel);
  }, [cloudModel]);

  React.useEffect(() => {
    if (excludedDomains) {
      setLocalExcludedDomains(excludedDomains);
    }
  }, [excludedDomains]);

  React.useEffect(() => {
    if (unattachedNotes) {
      setLocalUnattachedNotes(unattachedNotes);
    }
  }, [unattachedNotes]);

  React.useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        if (purgeModalOpen && !isPurging) {
          setPurgeModalOpen(false);
        } else if (notesModalOpen) {
          setNotesModalOpen(false);
        }
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [purgeModalOpen, isPurging, notesModalOpen]);

  const handleSelectPreset = (preset: string) => {
    setDomainInput(preset);
    setDomainInputError(null);
  };

  const handleStartExclude = async (e?: React.FormEvent) => {
    if (e) e.preventDefault();
    setDomainInputError(null);
    const norm = normalizeDomain(domainInput);
    if (!norm.valid || !norm.domain) {
      setDomainInputError(norm.error || "Invalid domain format");
      return;
    }

    try {
      const preview = onPreviewPurge
        ? await onPreviewPurge(norm.domain, includeSubdomains)
        : await invoke<PurgePreview>("preview_domain_purge", { domain: norm.domain, includeSubdomains });
      setPendingDomain(norm.domain);
      setPendingIncludeSubdomains(includeSubdomains);
      setPurgePreview(preview);
      setPurgeExistingHistory(true);
      setPurgeModalOpen(true);
    } catch (err: any) {
      logger.error("SettingsPanel", "preview_purge_failed");
      setDomainInputError(String(err));
    }
  };

  const handleConfirmExclude = async () => {
    if (!pendingDomain) return;
    setIsPurging(true);
    try {
      const report = onAddExcludedDomain
        ? await onAddExcludedDomain(pendingDomain, pendingIncludeSubdomains, purgeExistingHistory)
        : await invoke<PurgeReport>("add_excluded_domain", {
            domain: pendingDomain,
            includeSubdomains: pendingIncludeSubdomains,
            purgeHistory: purgeExistingHistory,
          });

      setPurgeReportToast(report);
      setTimeout(() => setPurgeReportToast(null), 6000);
      setDomainInput("");
      setPurgeModalOpen(false);

      if (!onAddExcludedDomain) {
        const updated = await invoke<ExclusionEntry[]>("get_excluded_domains");
        setLocalExcludedDomains(updated);
        const updatedNotes = await invoke<JournalEntry[]>("get_unattached_journal_notes");
        setLocalUnattachedNotes(updatedNotes);
      }
    } catch (err: any) {
      logger.error("SettingsPanel", "exclude_domain_failed");
      setDomainInputError(String(err));
    } finally {
      setIsPurging(false);
    }
  };

  const handleRemoveExcluded = async (domain: string) => {
    try {
      if (onRemoveExcludedDomain) {
        await onRemoveExcludedDomain(domain);
      } else {
        await invoke("remove_excluded_domain", { domain });
        const updated = await invoke<ExclusionEntry[]>("get_excluded_domains");
        setLocalExcludedDomains(updated);
      }
    } catch (err) {
      logger.error("SettingsPanel", "remove_excluded_domain_failed");
    }
  };

  const handleCopyNote = async (note: JournalEntry) => {
    try {
      await navigator.clipboard.writeText(note.notes);
      setCopiedNoteId(note.id || -1);
      setTimeout(() => setCopiedNoteId(null), 2000);
    } catch (err) {
      logger.error("SettingsPanel", "copy_note_failed");
    }
  };
  const [appVersion, setAppVersion] = React.useState<string>("");
  const [customImage, setCustomImage] = React.useState<string | null>(null);
  const [customQuote, setCustomQuote] = React.useState<string>("");
  const [connectionStatus, setConnectionStatus] = React.useState<'idle' | 'testing' | 'connected' | 'disconnected'>('idle');
  const [connectionMessage, setConnectionMessage] = React.useState<string>("");
  const [categoryOverrides, setCategoryOverrides] = React.useState<CategoryOverrides>(getCategoryOverrides);
  const [newOverrideApp, setNewOverrideApp] = React.useState("");
  const [newOverrideCategory, setNewOverrideCategory] = React.useState<ActivityCategory>("development");
  const [copiedExtLink, setCopiedExtLink] = React.useState(false);
  const CHROME_STORE_URL = "https://chromewebstore.google.com/detail/lifemirror-desktop/pblffjiaheggbamkjaojabdaemkflhmm";
  const PLAY_STORE_URL = "https://play.google.com/store/apps/details?id=com.pieapps.lifemirror";

  const handleCopyExtensionLink = async () => {
    try {
      await navigator.clipboard.writeText(CHROME_STORE_URL);
      setCopiedExtLink(true);
      setTimeout(() => setCopiedExtLink(false), 2500);
    } catch (err) {
      logger.error("SettingsPanel", "copy_extension_link_failed");
    }
  };

  const handleAddOverride = () => {
    if (!newOverrideApp.trim()) return;
    const key = newOverrideApp.trim().toLowerCase();
    const updated = { ...categoryOverrides, [key]: newOverrideCategory };
    setCategoryOverrides(updated);
    saveCategoryOverrides(updated);
    setNewOverrideApp("");
  };

  const handleRemoveOverride = (appKey: string) => {
    const updated = { ...categoryOverrides };
    delete updated[appKey];
    setCategoryOverrides(updated);
    saveCategoryOverrides(updated);
  };

  const loadSettings = async () => {
    try {
      const img = await invoke<string>("get_db_setting", { key: "toast_custom_image" });
      if (img && img.length > 0 && img !== "false") {
        setCustomImage(img);
      }
      const quote = await invoke<string>("get_db_setting", { key: "toast_custom_quote" });
      if (quote && quote !== "false") {
        setCustomQuote(quote);
      }
      const reqIntent = await invoke<string>("get_db_setting", { key: "distraction_require_intention" });
      if (reqIntent === "false" || reqIntent === "true") {
        setRequireIntention(reqIntent !== "false");
      }
      const allowKw = await invoke<string>("get_db_setting", { key: "distraction_allow_goal_keywords" });
      if (allowKw === "false" || allowKw === "true") {
        setAllowGoalKeywords(allowKw !== "false");
      }
    } catch (e) {
      logger.error("SettingsPanel", "load_custom_image_failed");
    }
  };

  const loadRules = async () => {
    try {
      const rules = await invoke<Array<{id: number, rule_type: string, value: string, is_active: boolean}>>("get_distraction_rules_list");
      setDistractionRules(rules);
    } catch (err) {
      logger.error("SettingsPanel", "load_distraction_rules_failed");
    }
  };

  React.useEffect(() => {
    loadRules();
    loadSettings();
    getVersion().then(setAppVersion).catch(() => logger.error("SettingsPanel", "get_version_failed"));
  }, []);

  const handleImageUpload = (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    if (!file) return;

    const reader = new FileReader();
    reader.onload = (event) => {
      const base64String = event.target?.result as string;
      const img = new Image();
      img.onload = async () => {
        const canvas = document.createElement("canvas");
        const MAX_SIZE = 256;
        let width = img.width;
        let height = img.height;

        if (width > height) {
          if (width > MAX_SIZE) {
            height *= MAX_SIZE / width;
            width = MAX_SIZE;
          }
        } else {
          if (height > MAX_SIZE) {
            width *= MAX_SIZE / height;
            height = MAX_SIZE;
          }
        }

        canvas.width = width;
        canvas.height = height;
        const ctx = canvas.getContext("2d");
        ctx?.drawImage(img, 0, 0, width, height);
        
        const resizedBase64 = canvas.toDataURL("image/jpeg", 0.8);
        try {
          await invoke("set_db_setting", { key: "toast_custom_image", value: resizedBase64 });
          setCustomImage(resizedBase64);
        } catch (err) {
          logger.error("SettingsPanel", "save_custom_image_failed");
        }
      };
      img.src = base64String;
    };
    reader.readAsDataURL(file);
  };

  const clearCustomImage = async () => {
    try {
      await invoke("set_db_setting", { key: "toast_custom_image", value: "" });
      setCustomImage(null);
    } catch (err) {
      logger.error("SettingsPanel", "clear_custom_image_failed");
    }
  };

  const handleCustomQuoteBlur = async () => {
    try {
      await invoke("set_db_setting", { key: "toast_custom_quote", value: customQuote.trim() });
    } catch (err) {
      logger.error("SettingsPanel", "save_custom_quote_failed");
    }
  };

  React.useEffect(() => {
    setInputValue(String(minLogDuration));
  }, [minLogDuration]);

  React.useEffect(() => {
    setSubSessionInputValue(String(minSubSessionDuration));
  }, [minSubSessionDuration]);

  const handleAutostartToggle = async () => {
    setAutostartError(null);
    try {
      await toggleAutostart();
    } catch (err) {
      setAutostartError("System permissions blocked the autostart action.");
      setTimeout(() => setAutostartError(null), 5000);
    }
  };

  const handleMinLogDurationBlur = (val: string) => {
    let parsed = parseInt(val, 10);
    if (isNaN(parsed)) parsed = 60;
    const clamped = Math.max(60, Math.min(300, parsed));
    setMinLogDuration(clamped);
    setInputValue(String(clamped));
  };

  const handleMinSubSessionDurationBlur = (val: string) => {
    let parsed = parseInt(val, 10);
    if (isNaN(parsed)) parsed = 60;
    const clamped = Math.max(0, Math.min(300, parsed));
    updateMinSubSessionDuration(clamped);
    setSubSessionInputValue(String(clamped));
  };

  const notifyDistractionConfigChanged = () => {
    window.dispatchEvent(new CustomEvent("lifemirror:distraction-config-changed"));
  };

  const handleToggleRequireIntention = async (next: boolean) => {
    setRequireIntention(next);
    try {
      await invoke("set_db_setting", { key: "distraction_require_intention", value: next ? "true" : "false" });
      notifyDistractionConfigChanged();
    } catch {
      logger.error("SettingsPanel", "save_require_intention_failed");
    }
  };

  const handleToggleAllowGoalKeywords = async (next: boolean) => {
    setAllowGoalKeywords(next);
    try {
      await invoke("set_db_setting", { key: "distraction_allow_goal_keywords", value: next ? "true" : "false" });
    } catch {
      logger.error("SettingsPanel", "save_allow_goal_keywords_failed");
    }
  };

  const handleAddRule = async () => {
    if (!newRuleValue.trim()) return;
    try {
      await invoke("add_distraction_rule", { ruleType: "regex", value: newRuleValue.trim() });
      setNewRuleValue("");
      await loadRules();
      notifyDistractionConfigChanged();
    } catch (err) {
      logger.error("SettingsPanel", "add_rule_failed");
    }
  };

  const handleDeleteRule = async (id: number) => {
    try {
      await invoke("delete_distraction_rule", { id });
      await loadRules();
      notifyDistractionConfigChanged();
    } catch (err) {
      logger.error("SettingsPanel", "delete_rule_failed");
    }
  };

  const fetchInstalledOllamaModels = async (baseUrl: string) => {
    setLoadingOllamaModels(true);
    let timeoutId: ReturnType<typeof setTimeout> | undefined;
    try {
      const controller = new AbortController();
      timeoutId = setTimeout(() => controller.abort(), 2500);
      const res = await fetch(`${baseUrl.replace(/\/$/, '')}/api/tags`, { signal: controller.signal });
      if (res.ok) {
        const data = await res.json();
        if (data && Array.isArray(data.models)) {
          const names = data.models.map((m: any) => m.name || m.model).filter(Boolean);
          setInstalledOllamaModels(names);
        }
      }
    } catch {
      // Ignore tag fetch errors if offline or aborted
    } finally {
      if (timeoutId) clearTimeout(timeoutId);
      setLoadingOllamaModels(false);
    }
  };

  const handleTestConnection = async (isManualClick: boolean = false) => {
    let urlToTest = aiUrl;
    
    if (!aiUrl || aiUrl === "false") {
      if (isManualClick) {
        urlToTest = "http://localhost:11434";
        setAiUrl(urlToTest);
        if (!aiModel || aiModel === "false") {
          setAiModel("llama3.2");
        }
      } else {
        setConnectionStatus('disconnected');
        setConnectionMessage('Ollama endpoint is not configured.');
        return;
      }
    }

    setConnectionStatus('testing');
    setConnectionMessage('');
    try {
      const controller = new AbortController();
      const timeout = setTimeout(() => controller.abort(), 2500);
      const res = await fetch(`${urlToTest.replace(/\/$/, '')}/api/version`, { signal: controller.signal });
      clearTimeout(timeout);
      if (res.ok) {
        setConnectionStatus('connected');
        setConnectionMessage('Ollama is running and ready.');
        onAiConnectionTested?.(true);
        fetchInstalledOllamaModels(urlToTest);
      } else {
        setConnectionStatus('disconnected');
        setConnectionMessage(`Connection failed (Status: ${res.status}).`);
        onAiConnectionTested?.(false);
      }
    } catch (err: any) {
      setConnectionStatus('disconnected');
      setConnectionMessage('Ollama is offline or unreachable.');
      onAiConnectionTested?.(false);
    }
  };

  // Auto-test local connection only when in local AI mode
  React.useEffect(() => {
    if (aiMode === "local") {
      handleTestConnection(false);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [aiMode]);

  const tabs: Array<{ id: SettingsTab; label: string; title: string; icon: React.ComponentType<{ className?: string }> }> = [
    { id: "general", label: "General", title: "General & Tracking", icon: Clock },
    { id: "focus", label: "Privacy", title: "Privacy & Focus", icon: Shield },
    { id: "ai", label: "AI", title: "AI Engine Settings", icon: Sparkles },
    { id: "about", label: "About", title: "Support & Companion Apps", icon: BookOpen },
  ];

  const handleTabKeyDown = (e: React.KeyboardEvent, idx: number) => {
    let nextIdx: number | null = null;
    if (e.key === "ArrowRight") nextIdx = (idx + 1) % tabs.length;
    else if (e.key === "ArrowLeft") nextIdx = (idx - 1 + tabs.length) % tabs.length;
    else if (e.key === "Home") nextIdx = 0;
    else if (e.key === "End") nextIdx = tabs.length - 1;
    if (nextIdx === null) return;
    e.preventDefault();
    const nextTab = tabs[nextIdx].id;
    setActiveTab(nextTab);
    tabRefs.current[nextTab]?.focus();
  };

  return (
    <div className="glass rounded-2xl p-4 sm:p-6 pb-16 sm:pb-20 border border-[var(--border-color)] w-full text-left flex flex-col flex-1 h-full min-h-0 overflow-y-auto custom-scrollbar">
      {/* Header with Title, Version, and Close Button */}
      <div className="flex items-center justify-between gap-2 mb-4 pb-3 border-b border-[var(--border-color)] shrink-0">
        <div className="flex items-center gap-2">
          <Settings className="w-5 h-5 text-violet-400" aria-hidden="true" />
          <h2 className="text-base sm:text-lg font-bold text-[var(--text-color)]">Settings</h2>
        </div>
        <div className="flex items-center gap-2">
          {appVersion && (
            <span className="text-[10px] font-mono text-[var(--text-muted)] bg-[var(--surface-color)] px-2 py-0.5 rounded-md border border-[var(--border-color)]">
              v{appVersion}
            </span>
          )}
          {onClose && (
            <button
              type="button"
              onClick={onClose}
              aria-label="Close settings"
              title="Close settings"
              className="p-1.5 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-color)] hover:bg-zinc-500/10 transition-colors cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-violet-500"
            >
              <X className="w-4 h-4" />
            </button>
          )}
        </div>
      </div>

      {/* Accessible Tab Bar */}
      <div
        role="tablist"
        aria-label="Settings sections"
        className="grid grid-cols-4 gap-1 p-1 mb-5 bg-[var(--surface-color)] rounded-xl border border-[var(--border-color)] shrink-0"
      >
        {tabs.map((tab, idx) => {
          const Icon = tab.icon;
          const isActive = activeTab === tab.id;
          return (
            <button
              key={tab.id}
              ref={(el) => {
                tabRefs.current[tab.id] = el;
              }}
              id={`settings-tab-${tab.id}`}
              type="button"
              role="tab"
              aria-selected={isActive}
              tabIndex={isActive ? 0 : -1}
              onClick={() => setActiveTab(tab.id)}
              onKeyDown={(e) => handleTabKeyDown(e, idx)}
              title={tab.title}
              className={`relative flex items-center justify-center gap-1.5 py-1.5 px-1 sm:px-2 rounded-lg text-xs font-semibold transition-colors cursor-pointer focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-violet-500 ${
                isActive
                  ? "bg-violet-600 text-white shadow-sm shadow-violet-600/30 after:content-[''] after:absolute after:inset-x-3 after:bottom-0 after:border-b-2 after:border-white/80"
                  : "text-[var(--text-muted)] hover:text-[var(--text-color)] hover:bg-zinc-500/10"
              }`}
            >
              <Icon className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
              <span className="truncate">{tab.label}</span>
            </button>
          );
        })}
      </div>

      {/* TAB 1: GENERAL */}
      {activeTab === "general" && (
        <div
          role="tabpanel"
          aria-labelledby="settings-tab-general"
          className="space-y-5 animate-in fade-in duration-150"
        >
          {/* Chunk 1: Startup & Window Close */}
          <section className="rounded-xl border border-[var(--border-color)] bg-[var(--bg-color)]/20 divide-y divide-[var(--border-color)]/60">
            <div className="p-4 space-y-1.5">
              <div className="flex items-center justify-between gap-3">
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <Power className="w-4 h-4 text-[var(--text-muted)] shrink-0" aria-hidden="true" />
                    <span className="text-sm font-medium text-[var(--text-color)]">Start on Login</span>
                  </div>
                  <span className="text-xs text-[var(--text-muted)] block mt-0.5">
                    Launch quietly in the system tray at startup.
                  </span>
                </div>
                <ToggleSwitch
                  checked={isAutostartEnabled}
                  onChange={handleAutostartToggle}
                  label="Start on Login"
                />
              </div>
              {autostartError && (
                <p role="alert" className="text-[11px] text-red-500 font-medium flex items-center gap-1">
                  <AlertCircle className="w-3 h-3 shrink-0" />
                  <span>{autostartError}</span>
                </p>
              )}
            </div>

            {onToggleMinimizeToTrayOnClose && (
              <div className="p-4 space-y-1.5">
                <div className="flex items-center justify-between gap-3">
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <Minimize2 className="w-4 h-4 text-[var(--text-muted)] shrink-0" aria-hidden="true" />
                      <span className="text-sm font-medium text-[var(--text-color)]">Minimize to Tray on Close</span>
                    </div>
                    <span className="text-xs text-[var(--text-muted)] block mt-0.5">
                      Keep tracking in the background when closing the window. Turn off to quit on close.
                    </span>
                  </div>
                  <ToggleSwitch
                    checked={minimizeToTrayOnClose}
                    onChange={async () => {
                      sound.playClick();
                      setCloseActionError(null);
                      try {
                        await onToggleMinimizeToTrayOnClose();
                      } catch {
                        setCloseActionError("Could not save window close preference.");
                      }
                    }}
                    label="Minimize to Tray on Close"
                  />
                </div>
                {closeActionError && (
                  <p role="alert" className="text-[11px] text-red-500 font-medium flex items-center gap-1">
                    <AlertCircle className="w-3 h-3 shrink-0" />
                    <span>{closeActionError}</span>
                  </p>
                )}
              </div>
            )}
          </section>

          {/* Compact Browser Extension Callout */}
          <div className="px-4 py-3 rounded-xl border border-violet-500/20 bg-violet-500/5 flex items-center justify-between gap-3 flex-wrap">
            <div className="flex items-center gap-2.5 min-w-0">
              <Globe className="w-4 h-4 text-violet-400 shrink-0" aria-hidden="true" />
              <div className="min-w-0">
                <span className="text-xs font-semibold text-[var(--text-color)] block">Track Browser Tabs</span>
                <span className="text-[11px] text-[var(--text-muted)] block">
                  Works with Chrome, Brave, Edge, Arc, Opera &amp; Vivaldi.
                </span>
              </div>
            </div>
            <div className="flex items-center gap-1.5 shrink-0">
              <button
                type="button"
                onClick={handleCopyExtensionLink}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-[var(--border-color)] hover:bg-zinc-500/10 text-[11px] font-medium text-[var(--text-muted)] hover:text-[var(--text-color)] transition-colors cursor-pointer"
                title="Copy Chrome Web Store link"
              >
                {copiedExtLink ? <Check className="w-3 h-3 text-emerald-400" /> : <Copy className="w-3 h-3" />}
                <span>{copiedExtLink ? "Copied" : "Copy Link"}</span>
              </button>
              <button
                type="button"
                onClick={() => openUrl(CHROME_STORE_URL)}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 bg-violet-600 hover:bg-violet-500 text-white text-[11px] font-semibold rounded-lg transition-colors cursor-pointer"
              >
                <span>Install</span>
                <ExternalLink className="w-3 h-3" />
              </button>
            </div>
          </div>

          {/* Chunk 2: Appearance & Sound */}
          <section className="rounded-xl border border-[var(--border-color)] bg-[var(--bg-color)]/20 divide-y divide-[var(--border-color)]/60">
            {setTheme && (
              <div className="p-4 space-y-2.5">
                <div>
                  <span className="text-sm font-medium text-[var(--text-color)] block">Appearance</span>
                  <span className="text-xs text-[var(--text-muted)] block">Match your OS theme or pick Light / Dark.</span>
                </div>
                <div className="grid grid-cols-3 gap-1.5 p-1 rounded-xl bg-[var(--surface-color)] border border-[var(--border-color)] text-xs font-semibold">
                  {([
                    { id: "system", label: "System", Icon: Monitor },
                    { id: "light", label: "Light", Icon: Sun },
                    { id: "dark", label: "Dark", Icon: Moon },
                  ] as const).map(({ id, label, Icon }) => (
                    <button
                      key={id}
                      type="button"
                      aria-pressed={theme === id}
                      onClick={() => setTheme(id)}
                      className={`flex items-center justify-center gap-1.5 py-1.5 px-2 rounded-lg transition-all cursor-pointer ${
                        theme === id
                          ? "bg-violet-600 text-white shadow-xs"
                          : "text-[var(--text-muted)] hover:text-[var(--text-color)] hover:bg-zinc-500/10"
                      }`}
                    >
                      <Icon className="w-3.5 h-3.5 shrink-0" aria-hidden="true" />
                      <span>{label}</span>
                    </button>
                  ))}
                </div>
              </div>
            )}

            <div className="p-4 flex items-center justify-between gap-3">
              <div className="min-w-0">
                <div className="flex items-center gap-2">
                  <Volume2 className="w-4 h-4 text-violet-400 shrink-0" aria-hidden="true" />
                  <span className="text-sm font-medium text-[var(--text-color)]">Sound Effects</span>
                </div>
                <span className="text-xs text-[var(--text-muted)] block mt-0.5">
                  Subtle chimes when starting focus or ending your day.
                </span>
              </div>
              <div className="flex items-center gap-2 shrink-0">
                {soundEnabled && (
                  <button
                    type="button"
                    onClick={() => sound.playFocusIgnite()}
                    className="px-2.5 py-1 text-[11px] font-medium text-violet-500 dark:text-violet-400 hover:bg-violet-500/15 rounded-lg border border-violet-500/30 bg-violet-500/10 cursor-pointer transition-colors"
                  >
                    Preview
                  </button>
                )}
                <ToggleSwitch
                  checked={soundEnabled}
                  onChange={() => {
                    const next = !sound.getEnabled();
                    sound.setEnabled(next);
                    setSoundEnabled(next);
                    if (next) sound.playIgniteFocus();
                  }}
                  label="Sound Effects"
                />
              </div>
            </div>
          </section>

          {/* Chunk 3: Filtering & Categories */}
          <section className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-color)]/20 space-y-4">
            <div>
              <div className="flex items-center gap-2">
                <Sliders className="w-4 h-4 text-[var(--text-muted)]" aria-hidden="true" />
                <h3 className="text-sm font-medium text-[var(--text-color)]">Minimum Duration Filters</h3>
              </div>
              <p className="text-xs text-[var(--text-muted)] mt-0.5">
                Ignore brief app switches and quick tab glances.
              </p>
            </div>

            <div className="space-y-3">
              <div>
                <div className="flex items-center justify-between gap-3 mb-1.5">
                  <label htmlFor="min-app-duration" className="text-xs font-medium text-[var(--text-color)]">
                    Desktop Apps
                  </label>
                  <div className="flex items-center gap-1.5">
                    <input
                      id="min-app-duration"
                      type="number"
                      value={inputValue}
                      onChange={(e) => setInputValue(e.target.value)}
                      onBlur={(e) => handleMinLogDurationBlur(e.target.value)}
                      className="w-14 bg-[var(--bg-color)]/50 border border-[var(--border-color)] rounded-lg px-2 py-1 text-xs text-[var(--text-color)] text-center focus:outline-none focus:border-violet-500/50"
                      min={60}
                      max={300}
                    />
                    <span className="text-xs text-[var(--text-muted)]">s</span>
                  </div>
                </div>
                <input
                  type="range"
                  aria-label="Minimum app activity seconds"
                  min={60}
                  max={300}
                  value={minLogDuration}
                  onChange={(e) => setMinLogDuration(Number(e.target.value))}
                  className="w-full accent-violet-600 cursor-pointer h-1 rounded-lg appearance-none bg-zinc-200 dark:bg-zinc-700"
                />
              </div>

              <div className="pt-2 border-t border-[var(--border-color)]/50">
                <div className="flex items-center justify-between gap-3 mb-1.5">
                  <label htmlFor="min-tab-duration" className="text-xs font-medium text-[var(--text-color)]">
                    Browser Tabs &amp; Files <span className="text-[11px] font-normal text-[var(--text-muted)]">(0s = all)</span>
                  </label>
                  <div className="flex items-center gap-1.5">
                    <input
                      id="min-tab-duration"
                      type="number"
                      value={subSessionInputValue}
                      onChange={(e) => setSubSessionInputValue(e.target.value)}
                      onBlur={(e) => handleMinSubSessionDurationBlur(e.target.value)}
                      className="w-14 bg-[var(--bg-color)]/50 border border-[var(--border-color)] rounded-lg px-2 py-1 text-xs text-[var(--text-color)] text-center focus:outline-none focus:border-violet-500/50"
                      min={0}
                      max={300}
                    />
                    <span className="text-xs text-[var(--text-muted)]">s</span>
                  </div>
                </div>
                <input
                  type="range"
                  aria-label="Minimum tab and file duration seconds"
                  min={0}
                  max={300}
                  value={minSubSessionDuration}
                  onChange={(e) => updateMinSubSessionDuration(Number(e.target.value))}
                  className="w-full accent-violet-600 cursor-pointer h-1 rounded-lg appearance-none bg-zinc-200 dark:bg-zinc-700"
                />
              </div>
            </div>
          </section>

          {/* App & Website Categories (moved from Privacy) */}
          <section className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-color)]/20 space-y-3">
            <div>
              <div className="flex items-center gap-2">
                <Tag className="w-4 h-4 text-violet-400" aria-hidden="true" />
                <h3 className="text-sm font-medium text-[var(--text-color)]">App &amp; Website Categories</h3>
              </div>
              <p className="text-xs text-[var(--text-muted)] mt-0.5">
                Override how specific apps or domains are categorized.
              </p>
            </div>

            <div className="space-y-2">
              <input
                type="text"
                aria-label="App or domain name"
                value={newOverrideApp}
                onChange={(e) => setNewOverrideApp(e.target.value)}
                onKeyDown={(e) => { if (e.key === "Enter") handleAddOverride(); }}
                placeholder="App or domain (e.g. figma.com, slack)"
                className="w-full bg-[var(--bg-color)]/50 border border-[var(--border-color)] rounded-xl px-3 py-1.5 text-xs text-[var(--text-color)] focus:outline-none focus:border-violet-500/50"
              />
              <div className="flex items-center gap-2">
                <select
                  aria-label="Category"
                  value={newOverrideCategory}
                  onChange={(e) => setNewOverrideCategory(e.target.value as ActivityCategory)}
                  className="flex-1 bg-[var(--bg-color)]/50 border border-[var(--border-color)] rounded-xl px-2.5 py-1.5 text-xs text-[var(--text-color)] focus:outline-none cursor-pointer min-w-0"
                >
                  {Object.entries(CATEGORIES).map(([key, info]) => (
                    <option key={key} value={key}>
                      {info.name}
                    </option>
                  ))}
                </select>
                <button
                  type="button"
                  onClick={handleAddOverride}
                  disabled={!newOverrideApp.trim()}
                  className="px-3.5 py-1.5 bg-violet-600 hover:bg-violet-500 disabled:opacity-40 text-white text-xs font-semibold rounded-xl transition-all flex items-center gap-1 cursor-pointer shrink-0"
                >
                  <Plus className="w-3.5 h-3.5" />
                  <span>Add</span>
                </button>
              </div>
            </div>

            {Object.keys(categoryOverrides).length > 0 && (
              <div className="space-y-1.5 max-h-36 overflow-y-auto custom-scrollbar pr-0.5">
                {Object.entries(categoryOverrides).map(([appKey, catKey]) => {
                  const catInfo = CATEGORIES[catKey];
                  return (
                    <div
                      key={appKey}
                      className="flex items-center justify-between bg-[var(--bg-color)]/40 border border-[var(--border-color)]/60 rounded-xl px-3 py-1.5 text-xs min-w-0"
                    >
                      <div className="flex items-center gap-2 min-w-0 truncate pr-2">
                        <span className="font-mono text-[var(--text-color)] font-medium truncate">{appKey}</span>
                        <span className="text-[var(--text-muted)] text-[10px] shrink-0">→</span>
                        <span className="flex items-center gap-1 px-2 py-0.5 rounded-full text-[10px] font-semibold shrink-0" style={{ backgroundColor: `${catInfo.color}20`, color: catInfo.color }}>
                          <span className="w-1.5 h-1.5 rounded-full" style={{ backgroundColor: catInfo.color }} />
                          {catInfo.name}
                        </span>
                      </div>
                      <button
                        type="button"
                        onClick={() => handleRemoveOverride(appKey)}
                        aria-label={`Remove rule for ${appKey}`}
                        className="text-[var(--text-muted)] hover:text-red-400 p-1 transition-colors cursor-pointer shrink-0"
                        title="Remove Rule"
                      >
                        <Trash2 className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  );
                })}
              </div>
            )}
          </section>

          {/* Chunk 4: Notes Folder (Obsidian) */}
          <section className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-color)]/20 space-y-3">
            <div>
              <div className="flex items-center gap-2">
                <BookOpen className="w-4 h-4 text-violet-400 shrink-0" aria-hidden="true" />
                <h3 className="text-sm font-medium text-[var(--text-color)]">Notes Folder</h3>
              </div>
              <p className="text-xs text-[var(--text-muted)] mt-0.5">
                Save daily activity notes as Markdown files (Obsidian-compatible).
              </p>
            </div>

            <div className="space-y-2">
              <div className="flex items-center gap-2">
                <input
                  type="text"
                  aria-label="Notes folder path"
                  value={vaultPathInput}
                  onChange={(e) => setVaultPathInput(e.target.value)}
                  placeholder="e.g. /home/user/Documents/LifeMirror Vault"
                  className="flex-1 px-3 py-1.5 text-xs font-mono rounded-xl bg-[var(--bg-color)] border border-[var(--border-color)] text-[var(--text-color)] focus:outline-none focus:ring-1 focus:ring-violet-500"
                />
                <button
                  type="button"
                  onClick={handleSaveVaultPath}
                  disabled={isSavingVaultPath}
                  className="px-3 py-1.5 rounded-xl bg-violet-600 hover:bg-violet-500 text-white text-xs font-semibold shadow-xs transition-colors cursor-pointer shrink-0"
                >
                  Save
                </button>
              </div>

              <div className="flex items-center justify-between gap-2 pt-0.5 flex-wrap">
                <button
                  type="button"
                  onClick={handleOpenVaultFolder}
                  className="inline-flex items-center gap-1.5 text-xs font-medium text-violet-600 dark:text-violet-400 hover:underline cursor-pointer"
                >
                  <FolderOpen className="w-3.5 h-3.5" />
                  <span>Open Folder</span>
                </button>

                <button
                  type="button"
                  onClick={handleResetVaultPath}
                  className="text-[11px] text-[var(--text-muted)] hover:text-[var(--text-color)] transition-colors cursor-pointer"
                >
                  Reset Default
                </button>
              </div>

              {vaultSaveMessage && (
                <p role="status" className="text-[11px] text-emerald-500 font-medium">{vaultSaveMessage}</p>
              )}

              <details className="pt-2 border-t border-[var(--border-color)]/60">
                <summary className="text-xs font-medium text-red-500/80 hover:text-red-500 cursor-pointer select-none">
                  Reset &amp; archive notes folder…
                </summary>
                <div className="mt-2.5 flex items-center justify-between gap-3">
                  <span className="text-[11px] text-[var(--text-muted)]">
                    Moves Markdown notes into <code className="font-mono">.trash/</code>. Database history stays untouched.
                  </span>
                  <button
                    type="button"
                    onClick={() => setIsClearVaultModalOpen(true)}
                    disabled={isClearingVault}
                    className="px-2.5 py-1 text-xs font-semibold rounded-lg border border-red-500/30 text-red-500 hover:bg-red-500/10 transition-colors cursor-pointer shrink-0 disabled:opacity-50"
                  >
                    {isClearingVault ? "Archiving..." : "Clear & Archive"}
                  </button>
                </div>
              </details>
            </div>
          </section>
        </div>
      )}

      {/* TAB 2: PRIVACY & FOCUS */}
      {activeTab === "focus" && (
        <div
          role="tabpanel"
          aria-labelledby="settings-tab-focus"
          className="space-y-5 animate-in fade-in duration-150"
        >
          {/* 1. Distraction Blocker (kept at top for direct deep-linking from Distraction Settings) */}
          <section className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-color)]/20 space-y-3.5">
            <div className="flex items-start justify-between gap-2 flex-wrap">
              <div>
                <div className="flex items-center gap-2">
                  <Target className="w-4 h-4 text-rose-400" aria-hidden="true" />
                  <h3 className="text-sm font-semibold text-[var(--text-color)]">Distraction Blocker</h3>
                </div>
                <p className="text-xs text-[var(--text-muted)] mt-0.5">
                  Shows a gentle reminder after 60s on blocked apps or sites.
                </p>
              </div>
              {(() => {
                const hasGoal = Boolean(activeIntention && activeIntention !== "false" && activeIntention.trim());
                if (distractionRules.length === 0) {
                  return (
                    <span className="text-[11px] font-medium px-2.5 py-0.5 rounded-full bg-zinc-500/10 text-[var(--text-muted)] border border-[var(--border-color)]">
                      No rules
                    </span>
                  );
                }
                if (!requireIntention) {
                  return (
                    <span className="text-[11px] font-semibold px-2.5 py-0.5 rounded-full bg-emerald-500/10 text-emerald-600 dark:text-emerald-400 border border-emerald-500/25">
                      Always guarding
                    </span>
                  );
                }
                if (hasGoal) {
                  return (
                    <span
                      className="text-[11px] font-semibold px-2.5 py-0.5 rounded-full bg-violet-500/15 text-violet-600 dark:text-violet-300 border border-violet-500/30 max-w-[200px] truncate"
                      title={`Guarding: ${activeIntention}`}
                    >
                      Guarding: {activeIntention}
                    </span>
                  );
                }
                return (
                  <span className="text-[11px] font-medium px-2.5 py-0.5 rounded-full bg-amber-500/10 text-amber-600 dark:text-amber-400 border border-amber-500/25">
                    Paused — set Today&apos;s Goal
                  </span>
                );
              })()}
            </div>

            <div className="space-y-2.5 p-3 rounded-xl bg-[var(--bg-color)]/35 border border-[var(--border-color)]">
              <div className="flex items-center justify-between gap-3">
                <div className="min-w-0">
                  <span className="text-xs font-medium text-[var(--text-color)] block">When to guard</span>
                  <span className="text-[11px] text-[var(--text-muted)] block">
                    {requireIntention
                      ? "Only while Today's Goal is set"
                      : "Always active"}
                  </span>
                </div>
                <div className="flex bg-[var(--bg-color)]/80 p-0.5 rounded-lg border border-[var(--border-color)] shrink-0">
                  <button
                    type="button"
                    aria-pressed={requireIntention}
                    onClick={() => handleToggleRequireIntention(true)}
                    className={`px-2.5 py-1 text-[11px] font-semibold rounded-md transition-colors cursor-pointer ${
                      requireIntention
                        ? "bg-violet-600 text-white"
                        : "text-[var(--text-muted)] hover:text-[var(--text-color)]"
                    }`}
                  >
                    With Goal
                  </button>
                  <button
                    type="button"
                    aria-pressed={!requireIntention}
                    onClick={() => handleToggleRequireIntention(false)}
                    className={`px-2.5 py-1 text-[11px] font-semibold rounded-md transition-colors cursor-pointer ${
                      !requireIntention
                        ? "bg-violet-600 text-white"
                        : "text-[var(--text-muted)] hover:text-[var(--text-color)]"
                    }`}
                  >
                    Always
                  </button>
                </div>
              </div>

              <label className="flex items-center justify-between gap-3 pt-2 border-t border-[var(--border-color)]/60 cursor-pointer">
                <div className="min-w-0">
                  <span className="text-xs font-medium text-[var(--text-color)] block">Allow if mentioned in Today&apos;s Goal</span>
                  <span className="text-[11px] text-[var(--text-muted)] block">
                    e.g. &ldquo;Publish YouTube demo&rdquo; allows youtube.com
                  </span>
                </div>
                <input
                  type="checkbox"
                  checked={allowGoalKeywords}
                  onChange={(e) => handleToggleAllowGoalKeywords(e.target.checked)}
                  className="h-4 w-4 rounded accent-violet-600 shrink-0 cursor-pointer"
                />
              </label>
            </div>

            <div className="flex gap-2">
              <input
                type="text"
                aria-label="Block site or app"
                value={newRuleValue}
                onChange={(e) => setNewRuleValue(e.target.value)}
                onKeyDown={(e) => { if (e.key === "Enter") handleAddRule(); }}
                placeholder="Block site or app (e.g., youtube.com, Discord)"
                className="flex-1 bg-[var(--bg-color)]/50 border border-[var(--border-color)] rounded-xl px-3 py-2 text-[var(--text-color)] focus:outline-none focus:border-rose-500/50 focus:ring-1 focus:ring-rose-500/30 font-mono text-xs"
              />
              <button
                type="button"
                onClick={handleAddRule}
                aria-label="Add distraction rule"
                className="bg-violet-600 hover:bg-violet-500 text-white px-3 py-2 rounded-xl border border-violet-500/50 transition-colors cursor-pointer flex items-center gap-1 text-xs font-semibold"
              >
                <Plus className="w-3.5 h-3.5" />
                <span>Add</span>
              </button>
            </div>

            {distractionRules.length > 0 && (
              <div className="space-y-1.5 max-h-36 overflow-y-auto pr-1 custom-scrollbar">
                {distractionRules.map((rule) => (
                  <div key={rule.id} className="flex items-center justify-between p-2 rounded-lg bg-[var(--bg-color)]/30 border border-[var(--border-color)]">
                    <span className="font-mono text-xs text-[var(--text-color)] truncate pr-2">{rule.value}</span>
                    <button
                      type="button"
                      onClick={() => handleDeleteRule(rule.id)}
                      aria-label={`Remove ${rule.value}`}
                      className="text-[var(--text-muted)] hover:text-red-400 p-1 rounded-md hover:bg-red-500/10 transition-colors cursor-pointer"
                    >
                      <X className="w-3.5 h-3.5" />
                    </button>
                  </div>
                ))}
              </div>
            )}

            {/* Progressive Disclosure: Reminder Customization & Focus Shortcut */}
            <div className="pt-2 border-t border-[var(--border-color)]/60 flex items-center justify-between text-xs text-[var(--text-muted)]">
              <span>Focus Mode Shortcut</span>
              <kbd className="px-2 py-0.5 text-[10px] font-mono font-bold bg-black/5 dark:bg-zinc-800/60 rounded-md border border-[var(--border-color)] text-[var(--text-color)]">
                ⌘D / Ctrl+D
              </kbd>
            </div>

            <details className="pt-1 border-t border-[var(--border-color)]/60">
              <summary className="text-xs font-medium text-[var(--text-muted)] hover:text-[var(--text-color)] cursor-pointer select-none py-1">
                Customize reminder quote &amp; photo
              </summary>
              <div className="mt-3 space-y-4">
                <div>
                  <label htmlFor="custom-reminder-quote" className="block text-xs font-medium text-[var(--text-color)] mb-1.5">
                    Reminder Quote
                  </label>
                  <input
                    id="custom-reminder-quote"
                    type="text"
                    value={customQuote}
                    onChange={(e) => setCustomQuote(e.target.value)}
                    onBlur={handleCustomQuoteBlur}
                    placeholder="e.g., Don't give up what you want most..."
                    className="w-full bg-[var(--bg-color)]/50 border border-[var(--border-color)] rounded-xl px-3 py-2 text-xs text-[var(--text-color)] focus:outline-none focus:border-violet-500/50 focus:ring-1 focus:ring-violet-500/30"
                  />
                </div>

                <div>
                  <label className="block text-xs font-medium text-[var(--text-color)] mb-1.5">
                    Reminder Photo <span className="font-normal text-[var(--text-muted)]">(optional, max 2MB)</span>
                  </label>
                  <div className="flex items-center gap-3">
                    {customImage ? (
                      <div className="relative w-12 h-12 rounded-lg overflow-hidden border border-[var(--border-color)] shrink-0">
                        <img src={customImage} alt="Custom reminder" className="w-full h-full object-cover" />
                        <button
                          type="button"
                          onClick={clearCustomImage}
                          aria-label="Remove reminder photo"
                          className="absolute inset-0 bg-black/50 opacity-0 hover:opacity-100 flex items-center justify-center transition-opacity cursor-pointer"
                        >
                          <X className="w-4 h-4 text-white" />
                        </button>
                      </div>
                    ) : (
                      <div className="w-12 h-12 rounded-lg border-2 border-dashed border-[var(--border-color)] flex items-center justify-center bg-[var(--bg-color)]/30 shrink-0">
                        <ShieldAlert className="w-5 h-5 text-[var(--text-muted)] opacity-50" aria-hidden="true" />
                      </div>
                    )}
                    <input
                      type="file"
                      accept="image/*"
                      aria-label="Upload reminder photo"
                      onChange={handleImageUpload}
                      className="block w-full text-xs text-[var(--text-muted)]
                        file:mr-3 file:py-1.5 file:px-3
                        file:rounded-lg file:border-0
                        file:text-xs file:font-medium
                        file:bg-violet-600 file:text-white
                        hover:file:bg-violet-700
                        file:cursor-pointer cursor-pointer transition-colors"
                    />
                  </div>
                </div>
              </div>
            </details>
          </section>

          {/* 2. Excluded Domains (moved from General) */}
          <section className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-color)]/20 space-y-3.5">
            <div>
              <div className="flex items-center gap-2">
                <ShieldAlert className="w-4 h-4 text-rose-400 shrink-0" aria-hidden="true" />
                <h3 className="text-sm font-semibold text-[var(--text-color)]">Excluded Domains (Never Track)</h3>
              </div>
              <p className="text-xs text-[var(--text-muted)] mt-0.5">
                Never record banking, health, or private sites. Syncs with your browser extension.
              </p>
            </div>

            {purgeReportToast && (
              <div role="status" className="p-3 rounded-xl bg-emerald-500/10 border border-emerald-500/20 text-xs text-emerald-400 flex items-start gap-2 animate-in fade-in">
                <CheckCircle className="w-4 h-4 shrink-0 mt-0.5" />
                <div>
                  <span className="font-semibold block">Excluded: {purgeReportToast.domain}</span>
                  <p className="text-[11px] text-emerald-300/80 mt-0.5">
                    Removed {purgeReportToast.sub_sessions_purged} browser visit(s) and {purgeReportToast.activity_logs_purged} app log(s).
                    {purgeReportToast.attached_notes_detached > 0 && ` ${purgeReportToast.attached_notes_detached} note(s) kept.`}
                  </p>
                </div>
              </div>
            )}

            {localUnattachedNotes.length > 0 && (
              <div className="p-3 rounded-xl bg-violet-500/10 border border-violet-500/20 flex items-center justify-between gap-2">
                <div className="flex items-center gap-2 min-w-0">
                  <FileText className="w-4 h-4 text-violet-400 shrink-0" />
                  <span className="text-xs text-[var(--text-color)] truncate">
                    {localUnattachedNotes.length} saved session note(s)
                  </span>
                </div>
                <button
                  type="button"
                  onClick={() => {
                    onRefreshUnattachedNotes?.();
                    setNotesModalOpen(true);
                  }}
                  className="px-2.5 py-1 rounded-lg bg-violet-600/20 hover:bg-violet-600/40 text-violet-700 dark:text-violet-300 hover:text-violet-900 dark:hover:text-white text-xs font-semibold transition-colors shrink-0 cursor-pointer"
                >
                  View Notes
                </button>
              </div>
            )}

            <div className="flex flex-wrap gap-1.5">
              {["chase.com", "paypal.com", "bankofamerica.com", "wellsfargo.com", "mychart.org"].map((preset) => (
                <button
                  key={preset}
                  type="button"
                  onClick={() => handleSelectPreset(preset)}
                  className="inline-flex items-center gap-1 text-[11px] font-medium px-2 py-0.5 rounded-md bg-[var(--surface-color)] border border-[var(--border-color)] text-[var(--text-color)] hover:border-violet-500/40 hover:text-violet-400 transition-colors cursor-pointer"
                >
                  <Plus className="w-2.5 h-2.5 text-zinc-400" />
                  <span>{preset}</span>
                </button>
              ))}
            </div>

            <form onSubmit={handleStartExclude} className="space-y-2">
              <div className="flex flex-col sm:flex-row gap-2">
                <input
                  type="text"
                  aria-label="Domain to exclude"
                  value={domainInput}
                  onChange={(e) => {
                    setDomainInput(e.target.value);
                    if (domainInputError) setDomainInputError(null);
                  }}
                  placeholder="e.g. chase.com, paypal.com"
                  className="flex-1 bg-[var(--bg-color)]/50 border border-[var(--border-color)] rounded-xl px-3 py-2 text-xs text-[var(--text-color)] placeholder:text-[var(--text-muted)]/50 focus:outline-none focus:border-violet-500/60 font-mono"
                />
                <button
                  type="submit"
                  disabled={!domainInput.trim()}
                  className="inline-flex items-center justify-center gap-1.5 px-3.5 py-2 bg-rose-600 hover:bg-rose-500 disabled:opacity-50 disabled:cursor-not-allowed text-white text-xs font-semibold rounded-xl transition-all cursor-pointer shrink-0"
                >
                  <Ban className="w-3.5 h-3.5" />
                  <span>Exclude</span>
                </button>
              </div>

              <label className="flex items-center gap-2 cursor-pointer text-xs text-[var(--text-muted)] select-none">
                <input
                  type="checkbox"
                  checked={includeSubdomains}
                  onChange={(e) => setIncludeSubdomains(e.target.checked)}
                  className="rounded border-[var(--border-color)] text-violet-600 focus:ring-0 w-3.5 h-3.5 accent-violet-600 cursor-pointer"
                />
                <span>Include subdomains (e.g. *.chase.com)</span>
              </label>

              {domainInputError && (
                <p role="alert" className="text-[11px] text-rose-400 font-medium flex items-center gap-1">
                  <AlertCircle className="w-3 h-3 shrink-0" />
                  <span>{domainInputError}</span>
                </p>
              )}
            </form>

            {localExcludedDomains.length > 0 && (
              <div className="pt-2 border-t border-[var(--border-color)]/60">
                <span className="text-[10px] uppercase tracking-wider font-semibold text-[var(--text-muted)] block mb-2">
                  Excluded ({localExcludedDomains.length})
                </span>
                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2 max-h-40 overflow-y-auto pr-1">
                  {localExcludedDomains.map((entry) => (
                    <div
                      key={entry.domain}
                      className="p-2 rounded-lg bg-[var(--surface-color)]/70 border border-[var(--border-color)] flex items-center justify-between gap-2"
                    >
                      <div className="min-w-0">
                        <span className="text-xs font-semibold text-[var(--text-color)] font-mono block truncate">
                          {entry.domain}
                        </span>
                        <span className="text-[10px] text-[var(--text-muted)] block">
                          {entry.include_subdomains ? "Includes subdomains" : "Exact site only"}
                        </span>
                      </div>
                      <button
                        type="button"
                        onClick={() => handleRemoveExcluded(entry.domain)}
                        aria-label={`Remove exclusion for ${entry.domain}`}
                        className="text-[var(--text-muted)] hover:text-rose-400 p-1 rounded transition-colors cursor-pointer shrink-0"
                        title={`Remove exclusion for ${entry.domain}`}
                      >
                        <X className="w-3.5 h-3.5" />
                      </button>
                    </div>
                  ))}
                </div>
              </div>
            )}
          </section>
        </div>
      )}

      {/* TAB 3: AI ENGINE */}
      {activeTab === "ai" && (
        <div
          role="tabpanel"
          aria-labelledby="settings-tab-ai"
          className="space-y-4 animate-in fade-in duration-150"
        >
          {isIncognito && (
            <div role="status" className="p-3 rounded-xl bg-amber-500/10 border border-amber-500/20 text-amber-500 text-xs flex items-center gap-2">
              <Shield className="w-4 h-4 shrink-0" />
              <span>Incognito is on — AI reflections are paused.</span>
            </div>
          )}

          {!trackingActive && (
            <div role="status" className="p-3 rounded-xl bg-zinc-500/10 border border-zinc-500/20 text-[var(--text-muted)] text-xs flex items-center gap-2">
              <AlertCircle className="w-4 h-4 shrink-0" />
              <span>Tracking is paused. You can still test your AI setup below.</span>
            </div>
          )}

          {/* Mode Selector + Active Configuration */}
          <div className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-color)]/20 space-y-4">
            <div className="space-y-2.5">
              <div className="flex items-center justify-between gap-2 flex-wrap">
                <div>
                  <h3 className="text-sm font-semibold text-[var(--text-color)]">AI Mode</h3>
                  <p className="text-xs text-[var(--text-muted)]">
                    Choose how reflections and focus insights run.
                  </p>
                </div>
                <button
                  type="button"
                  onClick={() => setShowTradeoffsModal(!showTradeoffsModal)}
                  className="text-xs text-violet-500 dark:text-violet-400 hover:underline font-medium inline-flex items-center gap-1 cursor-pointer"
                >
                  <span>{showTradeoffsModal ? "Hide comparison" : "Compare local vs. cloud"}</span>
                  {showTradeoffsModal ? <ChevronUp className="w-3.5 h-3.5" /> : <ChevronDown className="w-3.5 h-3.5" />}
                </button>
              </div>

              <div className="flex flex-col gap-2" role="radiogroup" aria-label="AI Mode">
                {/* On-Device */}
                <button
                  type="button"
                  role="radio"
                  aria-checked={selectedAiMode === "local"}
                  onClick={async () => {
                    setSelectedAiMode("local");
                    await onUpdateAiMode?.("local");
                  }}
                  className={`p-3 rounded-xl border text-left transition-all cursor-pointer flex flex-col gap-1 ${
                    selectedAiMode === "local"
                      ? "border-emerald-500/60 bg-emerald-500/10 text-[var(--text-color)]"
                      : "border-[var(--border-color)] bg-[var(--surface-color)]/60 hover:border-zinc-400/50 text-[var(--text-muted)]"
                  }`}
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 font-semibold text-xs sm:text-sm text-[var(--text-color)]">
                      <div className={`w-4 h-4 rounded-full border flex items-center justify-center shrink-0 ${
                        selectedAiMode === "local" ? "border-emerald-500 bg-emerald-500 text-white" : "border-[var(--border-color)]"
                      }`}>
                        {selectedAiMode === "local" && <div className="w-1.5 h-1.5 rounded-full bg-white" />}
                      </div>
                      <Cpu className="w-4 h-4 text-emerald-400 shrink-0" aria-hidden="true" />
                      <span>On-Device (Ollama)</span>
                    </div>
                    {selectedAiMode === "local" ? (
                      connectionStatus === "connected" ? (
                        <span className="text-[10px] font-semibold px-2 py-0.5 rounded-full bg-emerald-500/15 border border-emerald-500/30 text-emerald-500 dark:text-emerald-400 flex items-center gap-1 shrink-0">
                          <span className="w-1.5 h-1.5 rounded-full bg-emerald-400" />
                          Connected
                        </span>
                      ) : connectionStatus === "testing" ? (
                        <span className="text-[10px] font-semibold px-2 py-0.5 rounded-full bg-sky-500/15 border border-sky-500/30 text-sky-400 flex items-center gap-1 shrink-0">
                          <Loader2 className="w-2.5 h-2.5 animate-spin" />
                          Checking…
                        </span>
                      ) : (
                        <span className="text-[10px] font-semibold px-2 py-0.5 rounded-full bg-rose-500/15 border border-rose-500/30 text-rose-400 flex items-center gap-1 shrink-0">
                          <XCircle className="w-2.5 h-2.5" />
                          Offline
                        </span>
                      )
                    ) : (
                      <span className="text-[10px] font-medium px-2 py-0.5 rounded-full bg-emerald-500/10 text-emerald-500 dark:text-emerald-400 border border-emerald-500/20 shrink-0">
                        100% Private
                      </span>
                    )}
                  </div>
                  <p className="text-[11px] text-[var(--text-muted)] pl-6">
                    Runs locally on your machine. Free forever, nothing leaves your device.
                  </p>
                </button>

                {/* Online Service */}
                <button
                  type="button"
                  role="radio"
                  aria-checked={selectedAiMode === "cloud"}
                  onClick={async () => {
                    setSelectedAiMode("cloud");
                    await onUpdateAiMode?.("cloud");
                  }}
                  className={`p-3 rounded-xl border text-left transition-all cursor-pointer flex flex-col gap-1 ${
                    selectedAiMode === "cloud"
                      ? "border-violet-500/60 bg-violet-500/10 text-[var(--text-color)]"
                      : "border-[var(--border-color)] bg-[var(--surface-color)]/60 hover:border-zinc-400/50 text-[var(--text-muted)]"
                  }`}
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 font-semibold text-xs sm:text-sm text-[var(--text-color)]">
                      <div className={`w-4 h-4 rounded-full border flex items-center justify-center shrink-0 ${
                        selectedAiMode === "cloud" ? "border-violet-500 bg-violet-500 text-white" : "border-[var(--border-color)]"
                      }`}>
                        {selectedAiMode === "cloud" && <div className="w-1.5 h-1.5 rounded-full bg-white" />}
                      </div>
                      <Cloud className="w-4 h-4 text-violet-400 shrink-0" aria-hidden="true" />
                      <span>Cloud AI (Your Key)</span>
                    </div>
                    {selectedAiMode === "cloud" ? (
                      cloudApiKey ? (
                        <span className="text-[10px] font-semibold px-2 py-0.5 rounded-full bg-violet-500/15 border border-violet-500/30 text-violet-500 dark:text-violet-300 flex items-center gap-1 shrink-0">
                          <Check className="w-2.5 h-2.5" />
                          Ready
                        </span>
                      ) : (
                        <span className="text-[10px] font-semibold px-2 py-0.5 rounded-full bg-amber-500/15 border border-amber-500/30 text-amber-500 dark:text-amber-400 shrink-0">
                          Key Needed
                        </span>
                      )
                    ) : (
                      <span className="text-[10px] font-medium px-2 py-0.5 rounded-full bg-violet-500/10 text-violet-500 dark:text-violet-400 border border-violet-500/20 shrink-0">
                        Zero RAM
                      </span>
                    )}
                  </div>
                  <p className="text-[11px] text-[var(--text-muted)] pl-6">
                    Uses your own Gemini, Groq, OpenAI, or OpenRouter key. Zero local downloads.
                  </p>
                </button>

                {/* AI Off */}
                <button
                  type="button"
                  role="radio"
                  aria-checked={selectedAiMode === "off"}
                  onClick={async () => {
                    setSelectedAiMode("off");
                    await onUpdateAiMode?.("off");
                  }}
                  className={`p-3 rounded-xl border text-left transition-all cursor-pointer flex flex-col gap-1 ${
                    selectedAiMode === "off"
                      ? "border-zinc-500/60 bg-zinc-500/10 text-[var(--text-color)]"
                      : "border-[var(--border-color)] bg-[var(--surface-color)]/60 hover:border-zinc-400/50 text-[var(--text-muted)]"
                  }`}
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2 font-semibold text-xs sm:text-sm text-[var(--text-color)]">
                      <div className={`w-4 h-4 rounded-full border flex items-center justify-center shrink-0 ${
                        selectedAiMode === "off" ? "border-zinc-500 bg-zinc-500 text-white" : "border-[var(--border-color)]"
                      }`}>
                        {selectedAiMode === "off" && <div className="w-1.5 h-1.5 rounded-full bg-white" />}
                      </div>
                      <Ban className="w-4 h-4 text-zinc-400 shrink-0" aria-hidden="true" />
                      <span>AI Off</span>
                    </div>
                    <span className="text-[10px] font-medium px-2 py-0.5 rounded-full bg-zinc-500/10 text-zinc-500 dark:text-zinc-400 border border-zinc-500/20 shrink-0">
                      Tracking Only
                    </span>
                  </div>
                  <p className="text-[11px] text-[var(--text-muted)] pl-6">
                    Track activity and focus sessions with no AI processing.
                  </p>
                </button>
              </div>
            </div>

            {showTradeoffsModal && (
              <div className="p-3 rounded-xl border border-[var(--border-color)] bg-[var(--bg-color)]/60 text-xs space-y-2 animate-in fade-in duration-150 overflow-x-auto">
                <table className="w-full text-left text-[11px] border-collapse">
                  <thead>
                    <tr className="border-b border-[var(--border-color)] text-[var(--text-muted)]">
                      <th className="py-1.5 pr-2 font-medium">Spec</th>
                      <th className="py-1.5 pr-2 font-medium text-emerald-400">On-Device (Ollama)</th>
                      <th className="py-1.5 font-medium text-violet-400">Cloud (Your Key)</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-[var(--border-color)]/40 text-[var(--text-muted)]">
                    <tr>
                      <td className="py-1.5 font-medium text-[var(--text-color)]">Privacy</td>
                      <td className="py-1.5 text-emerald-400 font-medium">100% offline</td>
                      <td className="py-1.5">Direct HTTPS to provider</td>
                    </tr>
                    <tr>
                      <td className="py-1.5 font-medium text-[var(--text-color)]">Disk / RAM</td>
                      <td className="py-1.5">2–4.5 GB disk · 8–16 GB RAM</td>
                      <td className="py-1.5 text-emerald-400 font-medium">0 MB · Any laptop</td>
                    </tr>
                    <tr>
                      <td className="py-1.5 font-medium text-[var(--text-color)]">Cost</td>
                      <td className="py-1.5 text-emerald-400 font-medium">Free forever</td>
                      <td className="py-1.5">Free tiers or pay-per-use</td>
                    </tr>
                  </tbody>
                </table>
              </div>
            )}

            {/* ON-DEVICE (OLLAMA) CONFIG */}
            {selectedAiMode === "local" && (
              <div className="space-y-4 pt-3 border-t border-[var(--border-color)]">
                {/* Offline banner (shown only when disconnected) */}
                {connectionStatus === "disconnected" && (
                  <div className="p-3 rounded-xl border border-rose-500/30 bg-rose-500/10 text-xs space-y-2.5">
                    <div className="flex items-start gap-2 text-rose-400 font-semibold">
                      <AlertCircle className="w-4 h-4 shrink-0 mt-0.5" />
                      <div>
                        <span>Ollama isn&apos;t running</span>
                        <p className="text-[11px] text-[var(--text-muted)] font-normal mt-0.5">
                          Start Ollama locally or install it from{" "}
                          <button
                            type="button"
                            onClick={async () => {
                              try {
                                await openUrl("https://ollama.com");
                              } catch {
                                logger.error("SettingsPanel", "retry_failed_memory_nodes_failed");
                              }
                            }}
                            className="text-emerald-400 hover:underline font-medium cursor-pointer"
                          >
                            ollama.com
                          </button>.
                        </p>
                      </div>
                    </div>

                    <div className="p-2 rounded-lg bg-[var(--bg-color)]/80 border border-[var(--border-color)] flex items-center justify-between gap-2">
                      <code className="font-mono text-emerald-400 text-[11px] truncate select-all">
                        ollama run llama3.2
                      </code>
                      <button
                        type="button"
                        onClick={async () => {
                          try {
                            await navigator.clipboard.writeText("ollama run llama3.2");
                            setCopiedOllamaCmd(true);
                            setTimeout(() => setCopiedOllamaCmd(false), 2000);
                          } catch {
                            logger.error("SettingsPanel", "clear_cloud_ai_key_failed");
                          }
                        }}
                        className="px-2 py-1 rounded bg-[var(--surface-color)] hover:bg-zinc-500/20 text-[10px] font-medium text-[var(--text-color)] border border-[var(--border-color)] flex items-center gap-1 cursor-pointer shrink-0"
                      >
                        {copiedOllamaCmd ? <Check className="w-3 h-3 text-emerald-400" /> : <Copy className="w-3 h-3" />}
                        <span>{copiedOllamaCmd ? "Copied" : "Copy"}</span>
                      </button>
                    </div>
                  </div>
                )}

                {/* Model Selector */}
                <div className="space-y-2">
                  <div className="flex items-center justify-between">
                    <label htmlFor="ollama-model-select" className="text-xs font-semibold text-[var(--text-color)]">
                      Local Model
                    </label>
                    {loadingOllamaModels && (
                      <span className="text-[10px] text-[var(--text-muted)] flex items-center gap-1">
                        <Loader2 className="w-2.5 h-2.5 animate-spin" />
                        Detecting models…
                      </span>
                    )}
                  </div>

                  {installedOllamaModels.length > 0 ? (
                    <div>
                      {(() => {
                        const activeVal = aiModel === "false" ? "" : aiModel;
                        const hasExactMatch = installedOllamaModels.includes(activeVal);
                        const matchedTag = hasExactMatch
                          ? activeVal
                          : installedOllamaModels.find((m) => m === `${activeVal}:latest` || m.replace(/:latest$/, "") === activeVal) || activeVal;
                        return (
                          <select
                            id="ollama-model-select"
                            value={matchedTag}
                            onChange={(e) => setAiModel(e.target.value)}
                            className="w-full bg-[var(--bg-color)] border border-[var(--border-color)] rounded-xl px-3 py-2 text-xs text-[var(--text-color)] focus:outline-none focus:border-emerald-500/50 cursor-pointer"
                          >
                            {installedOllamaModels.map((m) => (
                              <option key={m} value={m}>
                                {m} {m.includes("llama3.2") ? "(Recommended)" : ""}
                              </option>
                            ))}
                            {!installedOllamaModels.includes(matchedTag) && activeVal && (
                              <option value={activeVal}>{activeVal} (Custom)</option>
                            )}
                          </select>
                        );
                      })()}
                    </div>
                  ) : (
                    <input
                      id="ollama-model-select"
                      type="text"
                      value={aiModel === "false" ? "" : aiModel}
                      onChange={(e) => setAiModel(e.target.value)}
                      placeholder="e.g. llama3.2"
                      className="w-full bg-[var(--bg-color)] border border-[var(--border-color)] rounded-xl px-3 py-2 text-xs text-[var(--text-color)] focus:outline-none focus:border-emerald-500/50"
                    />
                  )}

                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="text-[10px] text-[var(--text-muted)]">Presets:</span>
                    {[
                      { name: "llama3.2", label: "llama3.2 (3B)" },
                      { name: "qwen2.5:3b", label: "qwen2.5:3b" },
                      { name: "mistral", label: "mistral (7B)" },
                    ].map((preset) => (
                      <button
                        key={preset.name}
                        type="button"
                        onClick={() => setAiModel(preset.name)}
                        className={`text-[10px] px-2 py-0.5 rounded-full border transition-all cursor-pointer ${
                          aiModel === preset.name
                            ? "bg-emerald-500/20 border-emerald-500/40 text-emerald-500 dark:text-emerald-400 font-semibold"
                            : "bg-[var(--bg-color)] border-[var(--border-color)] text-[var(--text-muted)] hover:text-[var(--text-color)]"
                        }`}
                      >
                        {preset.label}
                      </button>
                    ))}
                  </div>
                </div>

                {/* Processing Mode */}
                <div className="pt-2 border-t border-[var(--border-color)]/60 space-y-2">
                  <span className="block text-xs font-semibold text-[var(--text-color)]">
                    When AI Runs
                  </span>
                  <div className="grid grid-cols-1 sm:grid-cols-2 gap-2" role="radiogroup" aria-label="When AI Runs">
                    <button
                      type="button"
                      role="radio"
                      aria-checked={aiProcessingMode === "on_demand"}
                      onClick={() => setAiProcessingMode?.("on_demand")}
                      className={`text-left p-3 rounded-xl border transition-all cursor-pointer ${
                        aiProcessingMode === "on_demand"
                          ? "border-emerald-500/60 bg-emerald-500/10 text-[var(--text-color)]"
                          : "border-[var(--border-color)] bg-[var(--bg-color)]/30 text-[var(--text-muted)]"
                      }`}
                    >
                      <div className="flex items-center justify-between mb-0.5">
                        <span className="text-xs font-bold text-[var(--text-color)]">On-Demand</span>
                        <span className="text-[9px] font-bold px-1.5 py-0.5 rounded bg-emerald-500/20 text-emerald-500 dark:text-emerald-400">
                          Recommended
                        </span>
                      </div>
                      <p className="text-[10px] text-[var(--text-muted)]">
                        Runs only when you click or open a reflection.
                      </p>
                    </button>

                    <button
                      type="button"
                      role="radio"
                      aria-checked={aiProcessingMode === "continuous"}
                      onClick={() => setAiProcessingMode?.("continuous")}
                      className={`text-left p-3 rounded-xl border transition-all cursor-pointer ${
                        aiProcessingMode === "continuous"
                          ? "border-violet-500/60 bg-violet-500/10 text-[var(--text-color)]"
                          : "border-[var(--border-color)] bg-[var(--bg-color)]/30 text-[var(--text-muted)]"
                      }`}
                    >
                      <span className="text-xs font-bold text-[var(--text-color)] block mb-0.5">Continuous</span>
                      <p className="text-[10px] text-[var(--text-muted)]">
                        Summarizes in the background (uses more battery).
                      </p>
                    </button>
                  </div>
                </div>

                {/* Advanced Endpoint URL */}
                <details className="pt-2 border-t border-[var(--border-color)]/60">
                  <summary className="text-[11px] text-[var(--text-muted)] hover:text-[var(--text-color)] font-medium cursor-pointer select-none">
                    Advanced: Ollama server URL
                  </summary>
                  <div className="mt-2 p-3 rounded-xl bg-[var(--bg-color)]/50 border border-[var(--border-color)] space-y-1.5">
                    <div className="flex items-center justify-between">
                      <label htmlFor="ollama-server-url" className="text-xs text-[var(--text-muted)] font-medium">Server URL</label>
                      <span className="text-[10px] text-emerald-400 font-medium">Default: http://localhost:11434</span>
                    </div>
                    <input
                      id="ollama-server-url"
                      type="text"
                      value={aiUrl === "false" ? "" : aiUrl}
                      onChange={(e) => {
                        setAiUrl(e.target.value);
                        setConnectionStatus("idle");
                        setConnectionMessage("");
                      }}
                      placeholder="http://localhost:11434"
                      className="w-full bg-[var(--bg-color)] border border-[var(--border-color)] rounded-lg px-3 py-1.5 text-xs text-[var(--text-color)] font-mono focus:outline-none focus:border-emerald-500/50"
                    />
                  </div>
                </details>

                {/* Single Unified Connection Status & Button */}
                <div className="pt-2 border-t border-[var(--border-color)] flex items-center justify-between gap-2">
                  <div className="text-xs min-w-0">
                    {connectionStatus !== "idle" && (
                      <span
                        role="status"
                        className={`flex items-center gap-1.5 text-xs font-medium ${
                          connectionStatus === "connected" ? "text-emerald-400" : "text-rose-400"
                        }`}
                      >
                        {connectionStatus === "connected" ? <CheckCircle className="w-3.5 h-3.5 shrink-0" /> : <XCircle className="w-3.5 h-3.5 shrink-0" />}
                        <span className="truncate">{connectionMessage}</span>
                      </span>
                    )}
                  </div>

                  <button
                    type="button"
                    onClick={async () => {
                      if (!aiUrl || aiUrl === "false") setAiUrl("http://localhost:11434");
                      if (!aiModel || aiModel === "false") setAiModel("llama3.2");
                      await handleTestConnection(true);
                    }}
                    disabled={connectionStatus === "testing"}
                    className="bg-emerald-600 hover:bg-emerald-500 disabled:opacity-50 text-white px-3.5 py-2 rounded-xl text-xs font-semibold transition-all flex items-center gap-1.5 cursor-pointer shrink-0"
                  >
                    {connectionStatus === "testing" ? (
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    ) : (
                      <RefreshCw className="w-3.5 h-3.5" />
                    )}
                    <span>{connectionStatus === "testing" ? "Checking..." : "Connect & Test"}</span>
                  </button>
                </div>
              </div>
            )}

            {/* ONLINE SERVICE (CLOUD) CONFIG */}
            {selectedAiMode === "cloud" && (
              <div className="space-y-4 pt-3 border-t border-[var(--border-color)] text-xs">
                <div>
                  <span className="block text-xs font-semibold text-[var(--text-color)] mb-1.5">
                    Provider
                  </span>
                  <div className="grid grid-cols-2 gap-2">
                    {[
                      { id: "gemini", name: "Gemini", tag: "Free AI Studio", tagCls: "text-emerald-500 dark:text-emerald-400", url: "https://generativelanguage.googleapis.com/v1beta/openai", model: "gemini-2.5-flash" },
                      { id: "groq", name: "Groq", tag: "Fast / Free Tier", tagCls: "text-emerald-500 dark:text-emerald-400", url: "https://api.groq.com/openai/v1", model: "llama-3.3-70b-versatile" },
                      { id: "openai", name: "OpenAI", tag: "gpt-4o-mini", tagCls: "text-[var(--text-muted)]", url: "https://api.openai.com/v1", model: "gpt-4o-mini" },
                      { id: "openrouter", name: "OpenRouter", tag: "Multiple Models", tagCls: "text-sky-500 dark:text-sky-400", url: "https://openrouter.ai/api/v1", model: "meta-llama/llama-3.3-70b-instruct:free" },
                    ].map((p) => (
                      <button
                        key={p.id}
                        type="button"
                        aria-pressed={localCloudProvider === p.id}
                        onClick={() => {
                          setLocalCloudProvider(p.id as "gemini" | "groq" | "openai" | "openrouter");
                          setLocalCloudUrl(p.url);
                          setLocalCloudModel(p.model);
                          setCloudTestStatus("idle");
                        }}
                        className={`p-2.5 rounded-xl border text-center transition-all cursor-pointer ${
                          localCloudProvider === p.id
                            ? "border-violet-500 bg-violet-500/15 text-[var(--text-color)] font-bold shadow-sm"
                            : "border-[var(--border-color)] bg-[var(--surface-color)] text-[var(--text-muted)] hover:border-zinc-400/50"
                        }`}
                      >
                        <span className="block text-xs font-semibold">{p.name}</span>
                        <span className={`text-[10px] font-medium ${p.tagCls}`}>{p.tag}</span>
                      </button>
                    ))}
                  </div>
                </div>

                {/* API Key Input */}
                <div>
                  <div className="flex items-center justify-between mb-1">
                    <label htmlFor="cloud-api-key" className="text-xs font-medium text-[var(--text-muted)]">
                      API Key
                    </label>
                    {localCloudProvider === "gemini" && (
                      <a href="https://aistudio.google.com/app/apikey" target="_blank" rel="noreferrer" className="text-[11px] text-violet-400 hover:underline inline-flex items-center gap-0.5">
                        Get Free Gemini Key <ExternalLink className="w-2.5 h-2.5" />
                      </a>
                    )}
                    {localCloudProvider === "groq" && (
                      <a href="https://console.groq.com/keys" target="_blank" rel="noreferrer" className="text-[11px] text-violet-400 hover:underline inline-flex items-center gap-0.5">
                        Get Free Groq Key <ExternalLink className="w-2.5 h-2.5" />
                      </a>
                    )}
                    {localCloudProvider === "openai" && (
                      <a href="https://platform.openai.com/api-keys" target="_blank" rel="noreferrer" className="text-[11px] text-violet-400 hover:underline inline-flex items-center gap-0.5">
                        Get OpenAI Key <ExternalLink className="w-2.5 h-2.5" />
                      </a>
                    )}
                  </div>

                  <div className="relative">
                    <input
                      id="cloud-api-key"
                      type={showCloudKey ? "text" : "password"}
                      value={localCloudKey}
                      onChange={(e) => {
                        setLocalCloudKey(e.target.value);
                        setCloudTestStatus("idle");
                      }}
                      placeholder="Paste your API key"
                      className="w-full bg-[var(--bg-color)] border border-[var(--border-color)] rounded-xl px-3 py-2 pr-10 text-xs text-[var(--text-color)] font-mono focus:outline-none focus:border-violet-500"
                    />
                    <button
                      type="button"
                      onClick={() => setShowCloudKey(!showCloudKey)}
                      aria-label={showCloudKey ? "Hide API key" : "Show API key"}
                      className="absolute right-2.5 top-1/2 -translate-y-1/2 text-[var(--text-muted)] hover:text-[var(--text-color)] cursor-pointer"
                    >
                      {showCloudKey ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
                    </button>
                  </div>
                </div>

                {/* Model */}
                <div className="space-y-1.5">
                  <label htmlFor="cloud-model-input" className="block text-xs font-medium text-[var(--text-muted)]">
                    Model
                  </label>
                  <input
                    id="cloud-model-input"
                    type="text"
                    value={localCloudModel}
                    onChange={(e) => setLocalCloudModel(e.target.value)}
                    placeholder="e.g. gemini-2.5-flash"
                    className="w-full bg-[var(--bg-color)] border border-[var(--border-color)] rounded-xl px-3 py-2 text-xs text-[var(--text-color)] font-mono"
                  />

                  <div className="flex flex-wrap items-center gap-1.5 pt-0.5">
                    {(localCloudProvider === "gemini"
                      ? ["gemini-2.5-flash", "gemini-2.0-flash"]
                      : localCloudProvider === "groq"
                      ? ["llama-3.3-70b-versatile", "llama-3.1-8b-instant"]
                      : localCloudProvider === "openai"
                      ? ["gpt-4o-mini", "gpt-4o"]
                      : []
                    ).map((m) => (
                      <button
                        key={m}
                        type="button"
                        onClick={() => setLocalCloudModel(m)}
                        className={`text-[10px] px-2 py-0.5 rounded border transition-all cursor-pointer ${
                          localCloudModel === m
                            ? "bg-violet-500/20 border-violet-500/40 text-violet-400 font-semibold"
                            : "bg-[var(--bg-color)] border-[var(--border-color)] text-[var(--text-muted)] hover:text-[var(--text-color)]"
                        }`}
                      >
                        {m}
                      </button>
                    ))}
                  </div>
                </div>

                {cloudTestStatus !== "idle" && (
                  <div
                    role="status"
                    className={`p-3 rounded-xl border text-xs flex items-center gap-2 ${
                      cloudTestStatus === "success"
                        ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-400"
                        : "bg-rose-500/10 border-rose-500/30 text-rose-400"
                    }`}
                  >
                    {cloudTestStatus === "success" ? <CheckCircle className="w-4 h-4 shrink-0" /> : <AlertCircle className="w-4 h-4 shrink-0" />}
                    <span>{cloudTestMessage}</span>
                  </div>
                )}

                <div className="pt-2 border-t border-[var(--border-color)] flex items-center justify-between gap-2 flex-wrap">
                  <button
                    type="button"
                    onClick={() => setShowDisclosureModal(true)}
                    className="text-xs text-[var(--text-muted)] hover:text-[var(--text-color)] underline inline-flex items-center gap-1 cursor-pointer"
                  >
                    <Eye className="w-3.5 h-3.5" />
                    <span>Preview Shared Data</span>
                  </button>

                  <button
                    type="button"
                    onClick={async () => {
                      if (!localCloudKey.trim()) {
                        setCloudTestStatus("error");
                        setCloudTestMessage("Please enter an API key first.");
                        return;
                      }
                      setIsSavingCloud(true);
                      setCloudTestStatus("idle");
                      setCloudTestMessage("");
                      try {
                        await invoke("test_cloud_connection", {
                          baseUrl: localCloudUrl,
                          apiKey: localCloudKey.trim(),
                          model: localCloudModel,
                        });
                        await onSaveCloudConfig?.(localCloudProvider, localCloudKey.trim(), localCloudUrl, localCloudModel);
                        setCloudTestStatus("success");
                        setCloudTestMessage("Connected and saved.");
                      } catch (err: any) {
                        setCloudTestStatus("error");
                        setCloudTestMessage(err?.toString() || "Connection failed. Check key and URL.");
                      } finally {
                        setIsSavingCloud(false);
                      }
                    }}
                    disabled={isSavingCloud || !localCloudKey.trim()}
                    className="px-4 py-2 rounded-xl bg-violet-600 hover:bg-violet-500 disabled:opacity-40 text-white font-semibold text-xs flex items-center gap-1.5 cursor-pointer"
                  >
                    {isSavingCloud ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <Check className="w-3.5 h-3.5" />}
                    <span>{isSavingCloud ? "Verifying..." : "Save & Connect"}</span>
                  </button>
                </div>

                {cloudApiKey && (
                  <div className="pt-3 border-t border-rose-500/20 flex items-center justify-between gap-2">
                    <span className="text-[11px] text-[var(--text-muted)]">
                      Key stored encrypted locally. Sent only on explicit AI clicks.
                    </span>
                    <button
                      type="button"
                      onClick={async () => {
                        await onRevokeCloudAccess?.();
                        setLocalCloudKey("");
                        setCloudTestStatus("idle");
                      }}
                      className="px-3 py-1.5 rounded-lg bg-rose-500/10 hover:bg-rose-500/20 text-rose-400 border border-rose-500/30 text-xs font-semibold cursor-pointer shrink-0"
                    >
                      Delete Key
                    </button>
                  </div>
                )}
              </div>
            )}
          </div>

          <CloudPrivacyDisclosureModal
            isOpen={showDisclosureModal}
            provider={localCloudProvider}
            model={localCloudModel}
            onConfirm={async () => {
              setShowDisclosureModal(false);
              await onSaveCloudConfig?.(localCloudProvider, localCloudKey.trim(), localCloudUrl, localCloudModel);
              setCloudTestStatus("success");
              setCloudTestMessage("Cloud configuration saved.");
            }}
            onCancel={() => setShowDisclosureModal(false)}
          />
        </div>
      )}

      {/* TAB 4: ABOUT & SUPPORT */}
      {activeTab === "about" && (
        <div
          role="tabpanel"
          aria-labelledby="settings-tab-about"
          className="space-y-4 animate-in fade-in duration-150"
        >
          {/* Help & Support */}
          <div className="p-4 rounded-xl border border-sky-500/20 bg-sky-500/5 flex items-center justify-between gap-3 flex-wrap">
            <div className="min-w-0">
              <div className="flex items-center gap-2">
                <LifeBuoy className="w-4 h-4 text-sky-400 shrink-0" aria-hidden="true" />
                <h3 className="text-sm font-semibold text-[var(--text-color)]">Help &amp; Support</h3>
              </div>
              <p className="text-xs text-[var(--text-muted)] mt-0.5 font-mono select-all">
                vrpieapps@gmail.com
              </p>
            </div>
            <button
              type="button"
              onClick={onSupportClick}
              className="px-3.5 py-1.5 bg-sky-600 hover:bg-sky-500 text-white text-xs font-semibold rounded-xl transition-all flex items-center gap-1.5 cursor-pointer shrink-0"
            >
              <LifeBuoy className="w-3.5 h-3.5" />
              <span>Contact Support</span>
            </button>
          </div>

          {/* Support Developer */}
          <div className="p-4 rounded-xl border border-rose-500/20 bg-rose-500/5 flex items-center justify-between gap-3 flex-wrap">
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2">
                <Heart className="w-4 h-4 text-rose-500 fill-rose-500/20 shrink-0" aria-hidden="true" />
                <h3 className="text-sm font-semibold text-[var(--text-color)]">Support LifeMirror</h3>
              </div>
              <p className="text-xs text-[var(--text-muted)] mt-0.5">
                Independent, local-first software with zero telemetry or subscriptions.
              </p>
            </div>
            <button
              type="button"
              onClick={onDonateClick}
              className="px-3.5 py-1.5 bg-rose-600 hover:bg-rose-500 text-white text-xs font-semibold rounded-xl transition-all flex items-center gap-1.5 cursor-pointer shrink-0"
            >
              <Heart className="w-3.5 h-3.5 fill-white/20" />
              <span>Support Developer</span>
            </button>
          </div>

          {/* Companion Apps */}
          <div className="rounded-xl border border-[var(--border-color)] bg-[var(--bg-color)]/20 divide-y divide-[var(--border-color)]/60">
            <div className="p-3.5 flex items-center justify-between gap-3">
              <div className="flex items-center gap-2.5 min-w-0">
                <Globe className="w-4 h-4 text-violet-400 shrink-0" aria-hidden="true" />
                <div className="min-w-0">
                  <span className="text-xs font-semibold text-[var(--text-color)] block truncate">Browser Extension</span>
                  <span className="text-[11px] text-[var(--text-muted)] block">Chrome, Brave, Edge, Arc, Opera, Vivaldi</span>
                </div>
              </div>
              <button
                type="button"
                onClick={() => openUrl(CHROME_STORE_URL)}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-violet-500/30 bg-violet-500/10 hover:bg-violet-500/20 text-violet-500 dark:text-violet-400 text-xs font-medium transition-colors shrink-0 cursor-pointer"
              >
                <span>Chrome Store</span>
                <ExternalLink className="w-3 h-3" />
              </button>
            </div>

            <div className="p-3.5 flex items-center justify-between gap-3">
              <div className="flex items-center gap-2.5 min-w-0">
                <Smartphone className="w-4 h-4 text-emerald-400 shrink-0" aria-hidden="true" />
                <div className="min-w-0">
                  <span className="text-xs font-semibold text-[var(--text-color)] block truncate">LifeMirror for Android</span>
                  <span className="text-[11px] text-[var(--text-muted)] block">Standalone offline time &amp; habit tracker</span>
                </div>
              </div>
              <button
                type="button"
                onClick={() => openUrl(PLAY_STORE_URL)}
                className="inline-flex items-center gap-1 px-2.5 py-1.5 rounded-lg border border-emerald-500/30 bg-emerald-500/10 hover:bg-emerald-500/20 text-emerald-500 dark:text-emerald-400 text-xs font-medium transition-colors shrink-0 cursor-pointer"
              >
                <span>Google Play</span>
                <ExternalLink className="w-3 h-3" />
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Purge Confirmation Modal */}
      {purgeModalOpen && purgePreview && createPortal(
        <div className="fixed inset-0 z-[100] flex items-center justify-center p-4">
          <div
            className="absolute inset-0 bg-black/60 backdrop-blur-sm transition-opacity"
            onClick={() => !isPurging && setPurgeModalOpen(false)}
          />
          <div className="relative bg-[var(--card-bg)] dark:bg-zinc-900 border border-[var(--border-color)] dark:border-zinc-800 rounded-2xl p-6 w-full max-w-md shadow-2xl animate-in zoom-in-95 duration-200 space-y-4 max-h-[90vh] overflow-y-auto">
            <div className="flex items-center gap-3">
              <div className="w-10 h-10 rounded-full bg-rose-500/10 flex items-center justify-center shrink-0">
                <Ban className="w-5 h-5 text-rose-500" />
              </div>
              <div>
                <h3 className="text-base font-semibold text-[var(--text-color)]">
                  Exclude {pendingDomain}
                </h3>
                <span className="text-xs text-[var(--text-muted)]">
                  {pendingIncludeSubdomains ? `All subdomains (*.${pendingDomain}) will be excluded` : `Only exact host (${pendingDomain})`}
                </span>
              </div>
            </div>

            {/* Impact Count Summary */}
            <div className="p-3.5 rounded-xl bg-[var(--surface-color)]/70 border border-[var(--border-color)] space-y-2 text-xs">
              <span className="font-semibold text-[var(--text-color)] block">Existing History in LifeMirror:</span>
              <div className="flex items-center justify-between text-[var(--text-muted)]">
                <span>Browser visits:</span>
                <span className="font-semibold font-mono text-[var(--text-color)]">{purgePreview.sub_sessions_count}</span>
              </div>
              <div className="flex items-center justify-between text-[var(--text-muted)]">
                <span>App activity logs:</span>
                <span className="font-semibold font-mono text-[var(--text-color)]">{purgePreview.activity_logs_count}</span>
              </div>
              {purgePreview.attached_notes_count > 0 && (
                <div className="flex items-center justify-between text-violet-400 font-medium pt-1 border-t border-[var(--border-color)]/50">
                  <span>Attached notes:</span>
                  <span>{purgePreview.attached_notes_count} (kept in Saved Notes)</span>
                </div>
              )}

              {purgePreview.matching_hosts.length > 0 && (
                <div className="pt-2 border-t border-[var(--border-color)]/50">
                  <span className="text-[10px] text-[var(--text-muted)] block mb-1">Subdomains found in history:</span>
                  <div className="flex flex-wrap gap-1">
                    {purgePreview.matching_hosts.map((host) => (
                      <span key={host} className="px-1.5 py-0.5 rounded bg-[var(--bg-color)] border border-[var(--border-color)] text-[10px] font-mono text-[var(--text-color)]">
                        {host}
                      </span>
                    ))}
                  </div>
                </div>
              )}
            </div>

            {/* Purge Choice (Directive 1) */}
            <div className="space-y-2">
              <span className="text-xs font-semibold text-[var(--text-color)] block">Choose action:</span>
              
              <label
                onClick={() => setPurgeExistingHistory(true)}
                className={`p-3 rounded-xl border flex items-start gap-3 cursor-pointer transition-colors ${
                  purgeExistingHistory
                    ? "border-rose-500/50 bg-rose-500/10"
                    : "border-[var(--border-color)] bg-[var(--bg-color)]/20 hover:border-zinc-500/30"
                }`}
              >
                <input
                  type="radio"
                  name="purge_choice"
                  checked={purgeExistingHistory}
                  onChange={() => setPurgeExistingHistory(true)}
                  className="mt-0.5 accent-rose-500"
                />
                <div>
                  <span className="text-xs font-semibold text-[var(--text-color)] block">
                    Delete past history for this site (recommended)
                  </span>
                  <p className="text-[11px] text-[var(--text-muted)] mt-0.5 leading-relaxed">
                    Permanently deletes matching visits, window titles, and AI summaries from LifeMirror. Your browser&apos;s own history is untouched.
                  </p>
                </div>
              </label>

              <label
                onClick={() => setPurgeExistingHistory(false)}
                className={`p-3 rounded-xl border flex items-start gap-3 cursor-pointer transition-colors ${
                  !purgeExistingHistory
                    ? "border-violet-500/50 bg-violet-500/10"
                    : "border-[var(--border-color)] bg-[var(--bg-color)]/20 hover:border-zinc-500/30"
                }`}
              >
                <input
                  type="radio"
                  name="purge_choice"
                  checked={!purgeExistingHistory}
                  onChange={() => setPurgeExistingHistory(false)}
                  className="mt-0.5 accent-violet-500"
                />
                <div>
                  <span className="text-xs font-semibold text-[var(--text-color)] block">
                    Keep past history, stop tracking going forward
                  </span>
                  <p className="text-[11px] text-[var(--text-muted)] mt-0.5 leading-relaxed">
                    Keeps earlier activity in LifeMirror, and stops recording visits to this site from now on.
                  </p>
                </div>
              </label>
            </div>

            {/* Reassurance notes */}
            <div className="p-2.5 rounded-lg bg-emerald-500/5 border border-emerald-500/20 text-[11px] text-emerald-400 flex items-center gap-2">
              <Shield className="w-3.5 h-3.5 shrink-0" />
              <span>Your browser&apos;s own history will not be touched.</span>
            </div>

            {/* Action buttons */}
            <div className="flex items-center gap-3 pt-2">
              <button
                type="button"
                disabled={isPurging}
                onClick={() => setPurgeModalOpen(false)}
                className="flex-1 py-2 rounded-xl text-xs font-medium text-[var(--text-color)] bg-[var(--bg-color)] border border-[var(--border-color)] hover:bg-black/5 dark:hover:bg-white/5 transition-colors cursor-pointer"
              >
                Cancel
              </button>
              <button
                type="button"
                disabled={isPurging}
                onClick={handleConfirmExclude}
                className="flex-1 py-2 rounded-xl text-xs font-semibold text-white bg-rose-600 hover:bg-rose-500 disabled:opacity-50 transition-colors cursor-pointer flex items-center justify-center gap-1.5"
              >
                  {isPurging ? (
                  <>
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    <span>Removing...</span>
                  </>
                ) : (
                  <span>Exclude Site</span>
                )}
              </button>
            </div>
          </div>
        </div>,
        document.body
      )}

      {/* Unattached Notes Modal */}
      {notesModalOpen && createPortal(
        <div className="fixed inset-0 z-[100] flex items-center justify-center p-4">
          <div
            className="absolute inset-0 bg-black/60 backdrop-blur-sm transition-opacity"
            onClick={() => setNotesModalOpen(false)}
          />
          <div className="relative bg-[var(--card-bg)] dark:bg-zinc-900 border border-[var(--border-color)] dark:border-zinc-800 rounded-2xl p-6 w-full max-w-lg shadow-2xl animate-in zoom-in-95 duration-200 space-y-4 max-h-[85vh] flex flex-col">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2.5">
                <FileText className="w-5 h-5 text-violet-400" />
                <h3 className="text-base font-semibold text-[var(--text-color)]">
                  Saved Session Notes
                </h3>
              </div>
              <button
                onClick={() => setNotesModalOpen(false)}
                className="text-[var(--text-muted)] hover:text-[var(--text-color)] p-1 rounded-lg transition-colors cursor-pointer"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <p className="text-xs text-[var(--text-muted)]">
              These notes were kept when their timeline entries were deleted during site exclusion. Your personal notes are never lost.
            </p>

            <div className="flex-1 overflow-y-auto space-y-2.5 pr-1">
              {localUnattachedNotes.length === 0 ? (
                <p className="text-xs text-[var(--text-muted)] italic py-4 text-center">
                  No saved notes found.
                </p>
              ) : (
                localUnattachedNotes.map((note, index) => (
                  <div
                    key={note.id || index}
                    className="p-3 rounded-xl bg-[var(--surface-color)] border border-[var(--border-color)] space-y-2"
                  >
                    <div className="flex items-center justify-between text-[10px] text-[var(--text-muted)]">
                      <span>{note.timestamp}</span>
                      <button
                        type="button"
                        onClick={() => handleCopyNote(note)}
                        className="inline-flex items-center gap-1 hover:text-violet-400 transition-colors cursor-pointer"
                      >
                        {copiedNoteId === note.id ? (
                          <>
                            <Check className="w-3 h-3 text-emerald-400" />
                            <span className="text-emerald-400 font-semibold">Copied</span>
                          </>
                        ) : (
                          <>
                            <Copy className="w-3 h-3" />
                            <span>Copy</span>
                          </>
                        )}
                      </button>
                    </div>
                    <p className="text-xs text-[var(--text-color)] whitespace-pre-wrap leading-relaxed">
                      {note.notes}
                    </p>
                  </div>
                ))
              )}
            </div>

            <div className="pt-2 border-t border-[var(--border-color)] flex justify-end">
              <button
                type="button"
                onClick={() => setNotesModalOpen(false)}
                className="px-4 py-2 rounded-xl text-xs font-semibold text-[var(--text-color)] bg-[var(--surface-color)] hover:bg-zinc-500/10 border border-[var(--border-color)] transition-colors cursor-pointer"
              >
                Close
              </button>
            </div>
          </div>
        </div>,
        document.body
      )}

      {/* Confirm Modal: Clear & Archive Vault */}
      <ConfirmModal
        isOpen={isClearVaultModalOpen}
        title="Clear & Archive Notes"
        message="This moves all Markdown notes (projects, topics, sessions, reviews) into a timestamped backup in .trash/ and resets your notes index. Your activity history is untouched. Continue?"
        onConfirm={handleClearVault}
        onCancel={() => setIsClearVaultModalOpen(false)}
      />
    </div>
  );
};
