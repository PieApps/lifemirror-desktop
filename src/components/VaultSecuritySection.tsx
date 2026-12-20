import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  AlertTriangle,
  Archive,
  CheckCircle2,
  Clock,
  Download,
  KeyRound,
  Loader2,
  Lock,
  Moon,
  ShieldAlert,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import {
  downloadVaultMetaExport,
  type CleanupReport,
  type PlatformLockCapabilities,
  type VaultConfig,
  type VaultMetaExport,
  type VaultStatus,
} from "../types/vault";
import {
  handleVaultErrorSignal,
  isVaultBusyError,
  VAULT_CONFIG_CHANGED_DOM_EVENT,
} from "../utils/vaultErrors";
import { SetPassphraseModal } from "./SetPassphraseModal";

interface VaultSecuritySectionProps {
  vaultStatus?: VaultStatus | null;
  onVaultStatusChange?: (next: VaultStatus) => void;
}

export const VaultSecuritySection: React.FC<VaultSecuritySectionProps> = ({
  vaultStatus: externalStatus,
  onVaultStatusChange,
}) => {
  const [localStatus, setLocalStatus] = useState<VaultStatus | null>(
    externalStatus ?? null
  );
  const [isSetModalOpen, setIsSetModalOpen] = useState(false);

  // Verify passphrase form state
  const [verifyInput, setVerifyInput] = useState("");
  const [verifying, setVerifying] = useState(false);
  const [verifyMessage, setVerifyMessage] = useState<{
    ok: boolean;
    text: string;
  } | null>(null);

  // Export & cleanup feedback
  const [exporting, setExporting] = useState(false);
  const [cleaning, setCleaning] = useState(false);
  const [actionFeedback, setActionFeedback] = useState<{
    ok: boolean;
    text: string;
  } | null>(null);

  // Lock & launch-protection config state
  const [vaultConfig, setVaultConfig] = useState<VaultConfig>({
    require_password_on_launch: false,
    remember_in_keyring: true,
    idle_lock_minutes: 0,
    lock_on_sleep: false,
  });
  const [platformCaps, setPlatformCaps] = useState<PlatformLockCapabilities>({
    os_idle_monitor: true,
    os_session_lock_monitor: true,
  });
  const [lockingNow, setLockingNow] = useState(false);
  const [savingConfig, setSavingConfig] = useState(false);
  const [configError, setConfigError] = useState<string | null>(null);
  const [showEnablePassPrompt, setShowEnablePassPrompt] = useState(false);
  const [enablePassInput, setEnablePassInput] = useState("");

  useEffect(() => {
    if (externalStatus !== undefined) {
      setLocalStatus(externalStatus);
    }
  }, [externalStatus]);

  useEffect(() => {
    let mounted = true;
    invoke<VaultStatus>("get_vault_status")
      .then((s) => {
        if (mounted) {
          setLocalStatus(s);
          onVaultStatusChange?.(s);
        }
      })
      .catch(() => {});

    invoke<VaultConfig>("get_vault_config")
      .then((cfg) => {
        if (mounted) setVaultConfig(cfg);
      })
      .catch(() => {});

    invoke<PlatformLockCapabilities>("get_platform_lock_capabilities")
      .then((caps) => {
        if (mounted) setPlatformCaps(caps);
      })
      .catch(() => {});

    const unlisten = listen<VaultStatus>("vault-status-changed", (event) => {
      setLocalStatus(event.payload);
      onVaultStatusChange?.(event.payload);
    });

    return () => {
      mounted = false;
      unlisten.then((fn) => fn());
    };
  }, [onVaultStatusChange]);

  const status = localStatus;
  if (!status) {
    return null;
  }

  const refreshStatus = async () => {
    try {
      const next = await invoke<VaultStatus>("get_vault_status");
      setLocalStatus(next);
      onVaultStatusChange?.(next);
    } catch {}
  };

  const handleVerifyPassphrase = async (e: React.FormEvent) => {
    e.preventDefault();
    setVerifyMessage(null);
    if (!verifyInput) {
      setVerifyMessage({ ok: false, text: "Enter your passphrase to verify." });
      return;
    }
    setVerifying(true);
    try {
      const matched = await invoke<boolean>("verify_passphrase", {
        passphrase: verifyInput,
      });
      setVerifyInput("");
      if (matched) {
        setVerifyMessage({
          ok: true,
          text: "Passphrase verified. You can now remove old key files below.",
        });
        await refreshStatus();
      } else {
        setVerifyMessage({
          ok: false,
          text: "Passphrase did not match.",
        });
      }
    } catch (err) {
      setVerifyMessage({
        ok: false,
        text: typeof err === "string" ? err : "Verification failed.",
      });
    } finally {
      setVerifying(false);
    }
  };

  const handleExportMeta = async () => {
    setExporting(true);
    setActionFeedback(null);
    try {
      const exported = await invoke<VaultMetaExport>("export_vault_meta");
      downloadVaultMetaExport(exported);
      setActionFeedback({
        ok: true,
        text: `Downloaded ${exported.filename} (recovery metadata — keep safe).`,
      });
    } catch (err) {
      setActionFeedback({
        ok: false,
        text: typeof err === "string" ? err : "Failed to export .vault_meta.json.",
      });
    } finally {
      setExporting(false);
    }
  };

  const handleConfirmCleanup = async () => {
    if (!status.rekey_confirmed) return;
    setCleaning(true);
    setActionFeedback(null);
    try {
      const report = await invoke<CleanupReport>("confirm_cleanup_old_key_artifacts");
      await refreshStatus();
      setActionFeedback({
        ok: true,
        text:
          report.deleted.length > 0
            ? `Removed ${report.deleted.length} old key/backup file(s).`
            : "No old key or backup files needed cleanup.",
      });
    } catch (err) {
      if (handleVaultErrorSignal(err)) return;
      setActionFeedback({
        ok: false,
        text: typeof err === "string" ? err : "Cleanup failed.",
      });
    } finally {
      setCleaning(false);
    }
  };

  const applyVaultConfig = async (
    next: Pick<
      VaultConfig,
      "require_password_on_launch" | "idle_lock_minutes" | "lock_on_sleep"
    >,
    passphrase?: string
  ) => {
    setSavingConfig(true);
    setConfigError(null);
    try {
      const saved = await invoke<VaultConfig>("update_vault_config", {
        requirePasswordOnLaunch: next.require_password_on_launch,
        idleLockMinutes: next.idle_lock_minutes,
        lockOnSleep: next.lock_on_sleep,
        passphrase: passphrase ?? null,
      });
      setVaultConfig(saved);
      setShowEnablePassPrompt(false);
      setEnablePassInput("");
      window.dispatchEvent(
        new CustomEvent(VAULT_CONFIG_CHANGED_DOM_EVENT, { detail: saved })
      );
      await refreshStatus();
    } catch (err) {
      if (handleVaultErrorSignal(err)) return;
      if (isVaultBusyError(err)) {
        setConfigError("Passphrase update is in progress. Please wait a moment and try again.");
      } else {
        const msg = typeof err === "string" ? err : "Failed to update lock settings.";
        if (msg.includes("PASSPHRASE_VERIFICATION_REQUIRED")) {
          setShowEnablePassPrompt(true);
          setConfigError("Enter your current passphrase to verify before enabling.");
        } else {
          setConfigError(msg);
        }
      }
    } finally {
      setSavingConfig(false);
    }
  };

  const handleLockAppNow = async () => {
    if (status.state === "busy") return;
    setLockingNow(true);
    setConfigError(null);
    try {
      const locked = await invoke<VaultStatus>("lock_vault");
      setLocalStatus(locked);
      onVaultStatusChange?.(locked);
    } catch (err) {
      if (isVaultBusyError(err)) {
        setConfigError("Cannot lock while passphrase update is in progress.");
      } else {
        setConfigError(typeof err === "string" ? err : "Failed to lock vault.");
      }
    } finally {
      setLockingNow(false);
    }
  };

  const handleToggleRequirePassword = async () => {
    setConfigError(null);
    if (!vaultConfig.require_password_on_launch) {
      if (status.is_legacy) {
        setConfigError(
          "Set a vault passphrase below before enabling Require password on launch."
        );
        return;
      }
      if (!status.rekey_confirmed) {
        setShowEnablePassPrompt(true);
        return;
      }
      await applyVaultConfig({
        require_password_on_launch: true,
        idle_lock_minutes: vaultConfig.idle_lock_minutes,
        lock_on_sleep: vaultConfig.lock_on_sleep,
      });
    } else {
      setShowEnablePassPrompt(false);
      setEnablePassInput("");
      await applyVaultConfig({
        require_password_on_launch: false,
        idle_lock_minutes: vaultConfig.idle_lock_minutes,
        lock_on_sleep: vaultConfig.lock_on_sleep,
      });
    }
  };

  const handleConfirmEnableRequirePassword = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!enablePassInput) {
      setConfigError("Enter your current vault passphrase to continue.");
      return;
    }
    await applyVaultConfig(
      {
        require_password_on_launch: true,
        idle_lock_minutes: vaultConfig.idle_lock_minutes,
        lock_on_sleep: vaultConfig.lock_on_sleep,
      },
      enablePassInput
    );
  };

  const IDLE_OPTIONS = [
    { value: 0, label: "Off" },
    { value: 5, label: "5m" },
    { value: 15, label: "15m" },
    { value: 30, label: "30m" },
    { value: 60, label: "60m" },
  ] as const;

  const recoveryBannerText =
    status.recovery_notice === "rolled_back_pending_meta"
      ? "Recovered cleanly from an interrupted passphrase change (previous passphrase kept)."
      : status.recovery_notice === "promoted_pending_meta"
      ? "Recovered and finished an interrupted passphrase update."
      : status.recovery_notice === "cleared_interrupted_rekey_flag"
      ? "Finished pending encryption metadata update from the previous startup."
      : null;

  const showRecoveryBadge = status.cleanable_artifacts.length > 0 || Boolean(recoveryBannerText);

  return (
    <section className="p-4 rounded-xl border border-[var(--border-color)] bg-[var(--bg-color)]/25 space-y-4">
      {/* Header + Lock Now */}
      <div className="flex items-start justify-between gap-3">
        <div className="flex items-start gap-2.5 min-w-0">
          <div className="w-8 h-8 rounded-lg bg-violet-500/15 border border-violet-500/30 text-violet-600 dark:text-violet-400 flex items-center justify-center shrink-0">
            <KeyRound className="w-4 h-4" />
          </div>
          <div className="min-w-0">
            <div className="flex items-center gap-2 flex-wrap">
              <h4 className="text-sm font-semibold text-[var(--text-color)]">
                Vault Lock &amp; Passphrase
              </h4>
              <span
                className={`px-2 py-0.5 rounded-full text-[10px] font-mono font-semibold border shrink-0 ${
                  status.is_legacy
                    ? "bg-amber-500/15 text-amber-800 dark:text-amber-300 border-amber-500/30"
                    : status.rekey_confirmed
                    ? "bg-emerald-500/15 text-emerald-800 dark:text-emerald-300 border-emerald-500/30"
                    : "bg-violet-500/15 text-violet-700 dark:text-violet-300 border-violet-500/30"
                }`}
              >
                {status.is_legacy
                  ? "Device Key"
                  : status.rekey_confirmed
                  ? "Verified"
                  : "Passphrase Set"}
              </span>
            </div>
            <p className="text-xs text-[var(--text-muted)] mt-0.5">
              {status.is_legacy
                ? "Encrypted locally with a device key. Set a passphrase to lock manually."
                : "Encrypted locally with your passphrase (AES-256)."}
            </p>
          </div>
        </div>

        <button
          type="button"
          disabled={lockingNow || status.state === "busy"}
          onClick={handleLockAppNow}
          className="px-3 py-1.5 rounded-lg bg-zinc-800 hover:bg-zinc-700 dark:bg-zinc-700 dark:hover:bg-zinc-600 text-white text-xs font-semibold flex items-center gap-1.5 transition-colors cursor-pointer disabled:opacity-50 shrink-0"
        >
          {lockingNow ? (
            <Loader2 className="w-3.5 h-3.5 animate-spin" />
          ) : (
            <Lock className="w-3.5 h-3.5" />
          )}
          <span>{status.state === "busy" ? "Updating..." : "Lock Now"}</span>
        </button>
      </div>

      {recoveryBannerText && (
        <div role="status" className="rounded-xl bg-amber-500/10 border border-amber-500/30 px-3 py-2 text-xs text-amber-800 dark:text-amber-300 flex items-center gap-2">
          <AlertTriangle className="w-4 h-4 shrink-0" />
          <span>{recoveryBannerText}</span>
        </div>
      )}

      {/* Lock Behavior Controls */}
      <div className="divide-y divide-[var(--border-color)]/60 border-t border-[var(--border-color)]/60">
        {/* Require password on launch */}
        <div className="py-3 space-y-2.5">
          <div className="flex items-center justify-between gap-3">
            <div className="min-w-0">
              <div className="text-xs font-semibold text-[var(--text-color)]">
                Require passphrase on launch
              </div>
              <div className="text-[11px] text-[var(--text-muted)]">
                {vaultConfig.require_password_on_launch
                  ? "Asks for your passphrase every time LifeMirror opens."
                  : "Unlocks automatically while your computer session is signed in."}
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={vaultConfig.require_password_on_launch}
              aria-label="Require passphrase on launch"
              disabled={savingConfig || status.state === "busy"}
              onClick={handleToggleRequirePassword}
              className={`relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer disabled:opacity-50 ${
                vaultConfig.require_password_on_launch
                  ? "bg-violet-600"
                  : "bg-zinc-400 dark:bg-zinc-800"
              }`}
            >
              <span
                className={`inline-block h-4 w-4 transform rounded-full bg-white transition-transform ${
                  vaultConfig.require_password_on_launch ? "translate-x-6" : "translate-x-1"
                }`}
              />
            </button>
          </div>

          {showEnablePassPrompt && !vaultConfig.require_password_on_launch && (
            <form
              onSubmit={handleConfirmEnableRequirePassword}
              className="rounded-xl border border-amber-500/35 bg-amber-500/10 p-3 space-y-2"
            >
              <div className="flex items-start gap-2">
                <ShieldAlert className="w-4 h-4 text-amber-600 dark:text-amber-400 shrink-0 mt-0.5" />
                <p className="text-[11px] text-amber-900 dark:text-amber-200 leading-relaxed">
                  Confirm your passphrase first. If forgotten, encrypted data cannot be recovered.
                </p>
              </div>
              <div className="flex gap-2">
                <input
                  type="password"
                  value={enablePassInput}
                  onChange={(e) => setEnablePassInput(e.target.value)}
                  placeholder="Current passphrase"
                  aria-label="Current passphrase"
                  className="flex-1 bg-[var(--bg-color)]/80 border border-[var(--border-color)] rounded-lg px-3 py-1.5 text-xs text-[var(--text-color)] focus:outline-none focus:border-violet-500"
                />
                <button
                  type="submit"
                  disabled={savingConfig}
                  className="px-3 py-1.5 rounded-lg bg-violet-600 hover:bg-violet-500 text-white text-xs font-semibold flex items-center gap-1.5 cursor-pointer disabled:opacity-60"
                >
                  {savingConfig ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  ) : (
                    <span>Verify &amp; Enable</span>
                  )}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setShowEnablePassPrompt(false);
                    setEnablePassInput("");
                    setConfigError(null);
                  }}
                  className="px-2.5 py-1.5 rounded-lg border border-[var(--border-color)] text-[var(--text-muted)] hover:text-[var(--text-color)] text-xs cursor-pointer"
                >
                  Cancel
                </button>
              </div>
            </form>
          )}
        </div>

        {/* Auto-lock when idle */}
        <div className="py-3 flex items-center justify-between gap-3 flex-wrap">
          <div className="flex items-center gap-1.5 min-w-0">
            <Clock className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0" />
            <div>
              <div className="text-xs font-semibold text-[var(--text-color)]">
                Auto-lock when idle
              </div>
              <div className="text-[11px] text-[var(--text-muted)]">
                {platformCaps.os_idle_monitor
                  ? "Locks after system-wide inactivity."
                  : "Locks after inactivity in the app."}
              </div>
            </div>
          </div>
          <div className="flex items-center gap-1 p-0.5 rounded-lg bg-[var(--bg-color)]/60 border border-[var(--border-color)]">
            {IDLE_OPTIONS.map((opt) => (
              <button
                key={opt.value}
                type="button"
                aria-pressed={vaultConfig.idle_lock_minutes === opt.value}
                disabled={savingConfig || status.state === "busy"}
                onClick={() =>
                  applyVaultConfig({
                    require_password_on_launch: vaultConfig.require_password_on_launch,
                    idle_lock_minutes: opt.value,
                    lock_on_sleep: vaultConfig.lock_on_sleep,
                  })
                }
                className={`px-2 py-1 rounded-md text-[11px] font-semibold transition-colors cursor-pointer disabled:opacity-50 ${
                  vaultConfig.idle_lock_minutes === opt.value
                    ? "bg-violet-600 text-white"
                    : "text-[var(--text-muted)] hover:text-[var(--text-color)]"
                }`}
              >
                {opt.label}
              </button>
            ))}
          </div>
        </div>

        {/* Lock on sleep / session lock */}
        <div className="py-3 flex items-center justify-between gap-3">
          <div className="flex items-start gap-2 min-w-0">
            <Moon className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0 mt-0.5" />
            <div>
              <div className="text-xs font-semibold text-[var(--text-color)]">
                {platformCaps.os_session_lock_monitor
                  ? "Lock on screen lock or sleep"
                  : "Lock when hidden to tray"}
              </div>
              <div className="text-[11px] text-[var(--text-muted)]">
                {platformCaps.os_session_lock_monitor
                  ? "Locks automatically when your screen locks or computer sleeps."
                  : "Locks when closing or hiding to the system tray."}
              </div>
            </div>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={vaultConfig.lock_on_sleep}
            aria-label={
              platformCaps.os_session_lock_monitor
                ? "Lock on screen lock or sleep"
                : "Lock when hidden to tray"
            }
            disabled={savingConfig || status.state === "busy"}
            onClick={() =>
              applyVaultConfig({
                require_password_on_launch: vaultConfig.require_password_on_launch,
                idle_lock_minutes: vaultConfig.idle_lock_minutes,
                lock_on_sleep: !vaultConfig.lock_on_sleep,
              })
            }
            className={`relative inline-flex h-6 w-11 shrink-0 items-center rounded-full transition-colors cursor-pointer disabled:opacity-50 ${
              vaultConfig.lock_on_sleep
                ? "bg-violet-600"
                : "bg-zinc-400 dark:bg-zinc-800"
            }`}
          >
            <span
              className={`inline-block h-4 w-4 transform rounded-full bg-white transition-transform ${
                vaultConfig.lock_on_sleep ? "translate-x-6" : "translate-x-1"
              }`}
            />
          </button>
        </div>
      </div>

      {configError && (
        <div role="alert" className="text-xs px-3 py-2 rounded-lg border bg-rose-500/10 border-rose-500/30 text-rose-700 dark:text-rose-300">
          {configError}
        </div>
      )}

      {/* Primary passphrase action */}
      <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
        <button
          type="button"
          onClick={() => setIsSetModalOpen(true)}
          className="px-3.5 py-2 rounded-xl bg-violet-600 hover:bg-violet-500 text-white text-xs font-semibold flex items-center gap-1.5 transition-colors cursor-pointer"
        >
          <KeyRound className="w-3.5 h-3.5" />
          <span>{status.is_legacy ? "Set Vault Passphrase" : "Change Vault Passphrase"}</span>
        </button>

        {actionFeedback && (
          <span
            role="status"
            className={`text-[11px] font-medium ${
              actionFeedback.ok
                ? "text-emerald-600 dark:text-emerald-400"
                : "text-rose-600 dark:text-rose-400"
            }`}
          >
            {actionFeedback.text}
          </span>
        )}
      </div>

      {/* Progressive Disclosure: Verification, Recovery & Technical Details */}
      <details open={showRecoveryBadge} className="group pt-2 border-t border-[var(--border-color)]/60">
        <summary className="text-xs font-medium text-[var(--text-muted)] hover:text-[var(--text-color)] cursor-pointer select-none flex items-center justify-between py-1">
          <span>
            Recovery, passphrase test &amp; technical details
            {status.cleanable_artifacts.length > 0 && (
              <span className="ml-2 px-1.5 py-0.5 rounded-full text-[10px] font-semibold bg-amber-500/15 text-amber-600 dark:text-amber-300 border border-amber-500/30">
                Cleanup available
              </span>
            )}
          </span>
        </summary>

        <div className="mt-3 space-y-3.5 text-xs">
          {/* Concise security behavior note */}
          <ul className="text-[11px] text-[var(--text-muted)] space-y-1 list-disc pl-4 leading-relaxed">
            <li>
              <strong>Lock Now</strong> clears the active key; if &ldquo;Require passphrase on launch&rdquo; is off, restarting the app unlocks automatically from your system keychain.
            </li>
            <li>
              With &ldquo;Require passphrase on launch&rdquo; on, the browser extension shows <code className="font-mono">LOCK</code> until you unlock the desktop app.
            </li>
          </ul>

          {/* Verify passphrase */}
          {!status.is_legacy && (
            <form onSubmit={handleVerifyPassphrase} className="space-y-2 pt-2 border-t border-[var(--border-color)]/50">
              <div className="flex items-center justify-between">
                <label htmlFor="verify-vault-passphrase" className="text-[11px] font-semibold text-[var(--text-color)] flex items-center gap-1.5">
                  <ShieldCheck className="w-3.5 h-3.5 text-emerald-600 dark:text-emerald-400" />
                  <span>Verify passphrase</span>
                </label>
                {status.rekey_confirmed && (
                  <span className="text-[10px] text-emerald-600 dark:text-emerald-400 flex items-center gap-1 font-medium">
                    <CheckCircle2 className="w-3 h-3" />
                    <span>Confirmed</span>
                  </span>
                )}
              </div>
              <div className="flex gap-2">
                <input
                  id="verify-vault-passphrase"
                  type="password"
                  value={verifyInput}
                  onChange={(e) => setVerifyInput(e.target.value)}
                  placeholder="Enter passphrase to verify"
                  className="flex-1 bg-[var(--bg-color)]/60 border border-[var(--border-color)] rounded-lg px-3 py-1.5 text-xs text-[var(--text-color)] focus:outline-none focus:border-violet-500"
                />
                <button
                  type="submit"
                  disabled={verifying}
                  className="px-3 py-1.5 rounded-lg bg-zinc-700 hover:bg-zinc-600 text-white text-xs font-semibold flex items-center gap-1.5 cursor-pointer disabled:opacity-60"
                >
                  {verifying ? <Loader2 className="w-3.5 h-3.5 animate-spin" /> : <span>Verify</span>}
                </button>
              </div>
              {verifyMessage && (
                <div
                  role="status"
                  className={`text-[11px] px-2.5 py-1.5 rounded-lg border ${
                    verifyMessage.ok
                      ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-800 dark:text-emerald-300"
                      : "bg-rose-500/10 border-rose-500/30 text-rose-700 dark:text-rose-300"
                  }`}
                >
                  {verifyMessage.text}
                </div>
              )}
            </form>
          )}

          {/* Cleanup banner */}
          {!status.is_legacy && status.cleanable_artifacts.length > 0 && (
            <div className="rounded-xl border border-amber-500/35 bg-amber-500/10 p-3 space-y-2">
              <div className="flex items-start gap-2">
                <Trash2 className="w-4 h-4 text-amber-600 dark:text-amber-400 shrink-0 mt-0.5" />
                <div className="space-y-1 flex-1 min-w-0">
                  <div className="text-xs font-semibold text-amber-900 dark:text-amber-200">
                    Old key &amp; backup files can be removed
                  </div>
                  <p className="text-[11px] text-amber-800 dark:text-amber-200/80">
                    {status.rekey_confirmed
                      ? "Passphrase verified. You can safely delete these legacy files:"
                      : "Verify your passphrase above before removing legacy files:"}
                  </p>
                  <ul className="text-[10px] font-mono text-amber-900/90 dark:text-amber-100/80 space-y-0.5 max-h-20 overflow-y-auto">
                    {status.cleanable_artifacts.map((path) => (
                      <li key={path} className="truncate" title={path}>
                        {path}
                      </li>
                    ))}
                  </ul>
                </div>
              </div>
              <button
                type="button"
                disabled={!status.rekey_confirmed || cleaning}
                onClick={handleConfirmCleanup}
                className="w-full py-1.5 px-3 rounded-lg bg-amber-700 hover:bg-amber-600 dark:bg-amber-600 dark:hover:bg-amber-500 disabled:opacity-55 disabled:cursor-not-allowed text-white text-xs font-semibold flex items-center justify-center gap-1.5 cursor-pointer transition-colors"
              >
                {cleaning ? (
                  <>
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    <span>Cleaning up...</span>
                  </>
                ) : (
                  <span>
                    {status.rekey_confirmed
                      ? "Remove Legacy Key Files"
                      : "Verify Passphrase Above First"}
                  </span>
                )}
              </button>
            </div>
          )}

          {/* Export metadata */}
          {!status.is_legacy && (
            <div className="flex items-center justify-between gap-2 pt-1">
              <span className="text-[11px] text-[var(--text-muted)]">Back up key recovery metadata (contains no password)</span>
              <button
                type="button"
                disabled={exporting}
                onClick={handleExportMeta}
                className="px-3 py-1.5 rounded-lg border border-[var(--border-color)] bg-[var(--surface-color)] hover:bg-zinc-500/10 text-[var(--text-color)] text-[11px] font-semibold flex items-center gap-1.5 transition-colors cursor-pointer disabled:opacity-50"
              >
                <Download className="w-3.5 h-3.5" />
                <span>Export .vault_meta.json</span>
              </button>
            </div>
          )}

          {/* Read-only leftover manual archives list */}
          {status.manual_archive_files.length > 0 && (
            <div className="pt-2 border-t border-[var(--border-color)]/50 space-y-1.5">
              <div className="flex items-center gap-1.5 text-[11px] font-semibold text-[var(--text-muted)]">
                <Archive className="w-3.5 h-3.5" />
                <span>Archived Files (Read-Only)</span>
              </div>
              <ul className="max-h-24 overflow-y-auto rounded-lg bg-[var(--bg-color)]/50 border border-[var(--border-color)] p-2 space-y-1 text-[10px] font-mono text-[var(--text-muted)]">
                {status.manual_archive_files.map((filePath) => (
                  <li key={filePath} className="truncate select-all" title={filePath}>
                    {filePath}
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      </details>

      <SetPassphraseModal
        isOpen={isSetModalOpen}
        isLegacy={status.is_legacy}
        onClose={() => setIsSetModalOpen(false)}
        onSuccess={(next) => {
          setLocalStatus(next);
          onVaultStatusChange?.(next);
          setVerifyMessage(null);
          setActionFeedback(null);
        }}
      />
    </section>
  );
};
