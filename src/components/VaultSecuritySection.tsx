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
          text: "Passphrase verified. Delayed cleanup of legacy key artifacts is now enabled.",
        });
        await refreshStatus();
      } else {
        setVerifyMessage({
          ok: false,
          text: "Passphrase did not match your current vault.",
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
        text: `Downloaded ${exported.filename} (non-secret KDF & salt metadata).`,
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
            ? `Removed ${report.deleted.length} legacy key/backup file(s).`
            : "No old key or pre-rekey backup files needed cleanup.",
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
        setConfigError("Vault rekey is in progress. Please wait a moment and try again.");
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
        setConfigError("Cannot lock while vault rekey is in progress.");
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
      ? "Recovered cleanly from an interrupted rekey (previous key preserved)."
      : status.recovery_notice === "promoted_pending_meta"
      ? "Recovered and finalized an interrupted vault passphrase update."
      : status.recovery_notice === "cleared_interrupted_rekey_flag"
      ? "Finalized pending rekey metadata from the previous startup."
      : null;

  return (
    <div className="p-4 rounded-2xl border border-[var(--border-color)] bg-[var(--bg-color)]/25 space-y-4">
      <div className="flex items-start justify-between gap-3">
        <div className="flex items-center gap-2.5">
          <div className="w-8 h-8 rounded-xl bg-violet-500/15 border border-violet-500/30 text-violet-600 dark:text-violet-400 flex items-center justify-center shrink-0">
            <KeyRound className="w-4 h-4" />
          </div>
          <div>
            <div className="text-xs font-bold text-[var(--text-color)]">
              Vault Passphrase & Recovery
            </div>
            <div className="text-[11px] text-[var(--text-muted)]">
              {status.is_legacy
                ? "Currently unlocked with legacy key; set a passphrase for Argon2id protection."
                : status.rekey_confirmed
                ? "Protected by your Argon2id vault passphrase (verified)."
                : "Protected by Argon2id passphrase (unverified on this device)."}
            </div>
          </div>
        </div>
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
            ? "LEGACY KEY"
            : status.rekey_confirmed
            ? "VERIFIED"
            : "PASSPHRASE"}
        </span>
      </div>

      {recoveryBannerText && (
        <div className="rounded-xl bg-amber-500/10 border border-amber-500/30 px-3 py-2 text-[11px] text-amber-800 dark:text-amber-300 flex items-center gap-2">
          <AlertTriangle className="w-3.5 h-3.5 shrink-0" />
          <span>{recoveryBannerText}</span>
        </div>
      )}

      {/* App Lock & Launch Protection */}
      <div className="rounded-xl border border-[var(--border-color)] bg-[var(--surface-color)]/60 p-3.5 space-y-3.5">
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2">
            <Lock className="w-3.5 h-3.5 text-violet-600 dark:text-violet-400 shrink-0" />
            <span className="text-xs font-bold text-[var(--text-color)]">
              App Lock & Session Protection
            </span>
          </div>
          <button
            type="button"
            disabled={lockingNow || status.state === "busy"}
            onClick={handleLockAppNow}
            className="px-3 py-1.5 rounded-xl bg-zinc-800 hover:bg-zinc-700 dark:bg-zinc-700 dark:hover:bg-zinc-600 text-white text-xs font-semibold flex items-center gap-1.5 transition-colors cursor-pointer disabled:opacity-50"
          >
            {lockingNow ? (
              <Loader2 className="w-3.5 h-3.5 animate-spin" />
            ) : (
              <Lock className="w-3.5 h-3.5" />
            )}
            <span>{status.state === "busy" ? "Rekeying..." : "Lock App Now"}</span>
          </button>
        </div>

        <p className="text-[11px] text-[var(--text-muted)] leading-relaxed">
          {vaultConfig.require_password_on_launch
            ? "Locking clears the in-memory database key and suspends tracking until you enter your passphrase."
            : "In-memory lock only: Lock App Now locks the running app, but restarting LifeMirror auto-unlocks from your OS keyring unless Require password on launch is enabled."}
        </p>

        {/* Require password on launch toggle */}
        <div className="pt-2.5 border-t border-[var(--border-color)] space-y-2">
          <div className="flex items-center justify-between gap-3">
            <div>
              <div className="text-xs font-semibold text-[var(--text-color)]">
                Require password on launch
              </div>
              <div className="text-[11px] text-[var(--text-muted)]">
                {vaultConfig.require_password_on_launch
                  ? "OS keyring cache cleared. Passphrase required every launch."
                  : "Default keyring mode: anyone in your unlocked OS session can open the app."}
              </div>
            </div>
            <button
              type="button"
              role="switch"
              aria-checked={vaultConfig.require_password_on_launch}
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

          <div className="rounded-lg bg-[var(--bg-color)]/45 border border-[var(--border-color)] px-2.5 py-2 text-[10.5px] text-[var(--text-muted)] space-y-1 leading-relaxed">
            <p>
              <span className="font-semibold text-[var(--text-color)]">Security model:</span>{" "}
              Default keyring caching only protects against keyring loss and removes plaintext{" "}
              <code className="font-mono">.vault_key</code> files. Real protection across restarts
              requires enabling <span className="font-semibold">Require password on launch</span>.
            </p>
            <p>
              <span className="font-semibold text-[var(--text-color)]">Browser extension:</span>{" "}
              Enabling this clears the OS keyring cache, so the companion extension cannot unlock
              the database and will show a <code className="font-mono">LOCK</code> badge (browser
              tab events sent while locked are dropped).
            </p>
          </div>

          {/* Inline passphrase verification dialog when enabling with unverified passphrase */}
          {showEnablePassPrompt && !vaultConfig.require_password_on_launch && (
            <form
              onSubmit={handleConfirmEnableRequirePassword}
              className="rounded-xl border border-amber-500/35 bg-amber-500/10 p-3 space-y-2"
            >
              <div className="flex items-start gap-2">
                <ShieldAlert className="w-4 h-4 text-amber-600 dark:text-amber-400 shrink-0 mt-0.5" />
                <div className="text-[11px] text-amber-900 dark:text-amber-200 leading-relaxed">
                  <span className="font-semibold block">
                    Verify your passphrase before clearing the OS keyring
                  </span>
                  Forgetting your passphrase after clearing the keyring causes permanent,
                  unrecoverable data loss. Enter your current passphrase to confirm:
                </div>
              </div>
              <div className="flex gap-2">
                <input
                  type="password"
                  value={enablePassInput}
                  onChange={(e) => setEnablePassInput(e.target.value)}
                  placeholder="Enter current passphrase..."
                  className="flex-1 bg-[var(--bg-color)]/80 border border-[var(--border-color)] rounded-xl px-3 py-1.5 text-xs text-[var(--text-color)] focus:outline-none focus:border-violet-500"
                />
                <button
                  type="submit"
                  disabled={savingConfig}
                  className="px-3 py-1.5 rounded-xl bg-violet-600 hover:bg-violet-500 text-white text-xs font-semibold flex items-center gap-1.5 cursor-pointer disabled:opacity-60"
                >
                  {savingConfig ? (
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                  ) : (
                    <span>Verify & Enable</span>
                  )}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setShowEnablePassPrompt(false);
                    setEnablePassInput("");
                    setConfigError(null);
                  }}
                  className="px-2.5 py-1.5 rounded-xl border border-[var(--border-color)] text-[var(--text-muted)] hover:text-[var(--text-color)] text-xs cursor-pointer"
                >
                  Cancel
                </button>
              </div>
            </form>
          )}
        </div>

        {/* Idle timeout selector */}
        <div className="pt-2.5 border-t border-[var(--border-color)] space-y-2">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-1.5">
              <Clock className="w-3.5 h-3.5 text-[var(--text-muted)]" />
              <span className="text-xs font-semibold text-[var(--text-color)]">
                Auto-lock when idle
              </span>
            </div>
            <div className="flex items-center gap-1 p-0.5 rounded-xl bg-[var(--bg-color)]/60 border border-[var(--border-color)]">
              {IDLE_OPTIONS.map((opt) => (
                <button
                  key={opt.value}
                  type="button"
                  disabled={savingConfig || status.state === "busy"}
                  onClick={() =>
                    applyVaultConfig({
                      require_password_on_launch: vaultConfig.require_password_on_launch,
                      idle_lock_minutes: opt.value,
                      lock_on_sleep: vaultConfig.lock_on_sleep,
                    })
                  }
                  className={`px-2 py-1 rounded-lg text-[11px] font-semibold transition-colors cursor-pointer disabled:opacity-50 ${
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
          <p className="text-[10.5px] text-[var(--text-muted)]">
            {platformCaps.os_idle_monitor
              ? "Monitors system-wide keyboard/mouse idle time even while hidden in the tray."
              : "Locks after inactivity in the app window or when hidden to the tray."}
          </p>
        </div>

        {/* Lock on sleep / session lock toggle */}
        <div className="pt-2.5 border-t border-[var(--border-color)] flex items-center justify-between gap-3">
          <div className="flex items-start gap-2">
            <Moon className="w-3.5 h-3.5 text-[var(--text-muted)] shrink-0 mt-0.5" />
            <div>
              <div className="text-xs font-semibold text-[var(--text-color)]">
                {platformCaps.os_session_lock_monitor
                  ? "Lock on Windows lock or sleep"
                  : "Lock when hidden to tray"}
              </div>
              <div className="text-[10.5px] text-[var(--text-muted)]">
                {platformCaps.os_session_lock_monitor
                  ? "Automatically locks when your Windows session locks (Win+L) or PC sleeps."
                  : "Automatically locks when closing or hiding the window to the system tray."}
              </div>
            </div>
          </div>
          <button
            type="button"
            role="switch"
            aria-checked={vaultConfig.lock_on_sleep}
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

        {configError && (
          <div className="text-[11px] px-2.5 py-1.5 rounded-lg border bg-rose-500/10 border-rose-500/30 text-rose-700 dark:text-rose-300">
            {configError}
          </div>
        )}
      </div>

      {/* Primary actions */}
      <div className="flex flex-wrap items-center gap-2">
        <button
          type="button"
          onClick={() => setIsSetModalOpen(true)}
          className="px-3.5 py-2 rounded-xl bg-violet-600 hover:bg-violet-500 text-white text-xs font-semibold flex items-center gap-1.5 transition-colors cursor-pointer"
        >
          <KeyRound className="w-3.5 h-3.5" />
          <span>Set / Overwrite Vault Passphrase</span>
        </button>

        {!status.is_legacy && (
          <button
            type="button"
            disabled={exporting}
            onClick={handleExportMeta}
            className="px-3.5 py-2 rounded-xl border border-[var(--border-color)] bg-[var(--surface-color)] hover:bg-zinc-500/10 text-[var(--text-color)] text-xs font-semibold flex items-center gap-1.5 transition-colors cursor-pointer disabled:opacity-50"
          >
            <Download className="w-3.5 h-3.5" />
            <span>Export .vault_meta.json</span>
          </button>
        )}
      </div>

      {/* Verify my passphrase */}
      {!status.is_legacy && (
        <form
          onSubmit={handleVerifyPassphrase}
          className="pt-3 border-t border-[var(--border-color)] space-y-2"
        >
          <div className="flex items-center justify-between">
            <label className="text-[11px] font-semibold text-[var(--text-color)] flex items-center gap-1.5">
              <ShieldCheck className="w-3.5 h-3.5 text-emerald-600 dark:text-emerald-400" />
              <span>Verify my passphrase</span>
            </label>
            {status.rekey_confirmed && (
              <span className="text-[10px] text-emerald-600 dark:text-emerald-400 flex items-center gap-1 font-medium">
                <CheckCircle2 className="w-3 h-3" />
                <span>Confirmed</span>
              </span>
            )}
          </div>
          <p className="text-[11px] text-[var(--text-muted)] leading-relaxed">
            Test that you remember your passphrase (required before removing old legacy key files).
          </p>
          <div className="flex gap-2">
            <input
              type="password"
              value={verifyInput}
              onChange={(e) => setVerifyInput(e.target.value)}
              placeholder="Enter current passphrase..."
              className="flex-1 bg-[var(--bg-color)]/60 border border-[var(--border-color)] rounded-xl px-3 py-1.5 text-xs text-[var(--text-color)] focus:outline-none focus:border-violet-500"
            />
            <button
              type="submit"
              disabled={verifying}
              className="px-3 py-1.5 rounded-xl bg-zinc-700 hover:bg-zinc-600 text-white text-xs font-semibold flex items-center gap-1.5 cursor-pointer disabled:opacity-60"
            >
              {verifying ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <span>Verify</span>
              )}
            </button>
          </div>
          {verifyMessage && (
            <div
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

      {/* Delayed cleanup banner (only shown once a passphrase has been set) */}
      {!status.is_legacy && status.cleanable_artifacts.length > 0 && (
        <div className="rounded-xl border border-amber-500/35 bg-amber-500/10 p-3 space-y-2">
          <div className="flex items-start gap-2">
            <Trash2 className="w-4 h-4 text-amber-600 dark:text-amber-400 shrink-0 mt-0.5" />
            <div className="space-y-1 flex-1 min-w-0">
              <div className="text-xs font-semibold text-amber-900 dark:text-amber-200">
                Old Key & Pre-Rekey Files Available for Cleanup
              </div>
              <p className="text-[11px] text-amber-800 dark:text-amber-200/80 leading-relaxed">
                {status.rekey_confirmed
                  ? "Your new passphrase has been verified. You may now remove these legacy key and pre-rekey backup files:"
                  : "Verify your passphrase above first before removing old .vault_key or pre-rekey backup files:"}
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
                  ? "Clean Up Old Key & Pre-Rekey Files"
                  : "Verify Passphrase Above to Enable Cleanup"}
              </span>
            )}
          </button>
        </div>
      )}

      {/* Action feedback */}
      {actionFeedback && (
        <div
          className={`text-[11px] px-3 py-2 rounded-xl border ${
            actionFeedback.ok
              ? "bg-emerald-500/10 border-emerald-500/30 text-emerald-800 dark:text-emerald-300"
              : "bg-rose-500/10 border-rose-500/30 text-rose-700 dark:text-rose-300"
          }`}
        >
          {actionFeedback.text}
        </div>
      )}

      {/* Read-only leftover manual archives list (.vault_key.archive.*, *.locked.bak, .archive.*) */}
      {status.manual_archive_files.length > 0 && (
        <div className="pt-3 border-t border-[var(--border-color)] space-y-1.5">
          <div className="flex items-center gap-1.5 text-[11px] font-semibold text-[var(--text-muted)]">
            <Archive className="w-3.5 h-3.5" />
            <span>Archived / Leftover Files (Read-Only)</span>
          </div>
          <p className="text-[10px] text-[var(--text-muted)]">
            Never auto-deleted. Inspect or delete manually in your data directory if no longer needed:
          </p>
          <ul className="max-h-24 overflow-y-auto rounded-lg bg-[var(--bg-color)]/50 border border-[var(--border-color)] p-2 space-y-1 text-[10px] font-mono text-[var(--text-muted)]">
            {status.manual_archive_files.map((filePath) => (
              <li key={filePath} className="truncate select-all" title={filePath}>
                {filePath}
              </li>
            ))}
          </ul>
        </div>
      )}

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
    </div>
  );
};
