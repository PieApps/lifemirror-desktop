import React, { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  AlertTriangle,
  Archive,
  Eye,
  EyeOff,
  KeyRound,
  Loader2,
  Lock,
  ShieldAlert,
  ShieldCheck,
} from "lucide-react";
import {
  evaluatePassphraseStrength,
  type VaultStatus,
} from "../types/vault";

interface VaultUnlockModalProps {
  status: VaultStatus;
  onUnlocked: (nextStatus: VaultStatus) => void;
}

export const VaultUnlockModal: React.FC<VaultUnlockModalProps> = ({
  status,
  onUnlocked,
}) => {
  const isNeedsSetup = status.state === "needs_setup";
  const isFatal = status.state === "fatal_error";
  const isMissingMeta = status.lock_reason === "missing_meta";
  const isPendingRecovery =
    status.lock_reason === "pending_rekey_recovery" || status.has_pending_meta;

  const [passphrase, setPassphrase] = useState("");
  const [confirmPassphrase, setConfirmPassphrase] = useState("");
  const [showPassphrase, setShowPassphrase] = useState(false);
  const [ackNoRecovery, setAckNoRecovery] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);

  // Explicit "Start fresh (archive existing files)" danger section
  const [showStartFresh, setShowStartFresh] = useState(isFatal || isMissingMeta);
  const [freshConfirmation, setFreshConfirmation] = useState("");
  const [freshPassphrase, setFreshPassphrase] = useState("");
  const [freshConfirmPassphrase, setFreshConfirmPassphrase] = useState("");
  const [freshAckNoRecovery, setFreshAckNoRecovery] = useState(false);
  const [freshSubmitting, setFreshSubmitting] = useState(false);
  const [freshError, setFreshError] = useState<string | null>(null);

  const setupStrength = evaluatePassphraseStrength(passphrase);
  const freshStrength = evaluatePassphraseStrength(freshPassphrase);

  const handleInitNewVault = async (e: React.FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    if (passphrase.length < 8) {
      setErrorMsg("Please choose a passphrase of at least 8 characters.");
      return;
    }
    if (passphrase !== confirmPassphrase) {
      setErrorMsg("Passphrases do not match.");
      return;
    }
    if (!ackNoRecovery) {
      setErrorMsg("Please acknowledge that lost passphrases cannot be recovered.");
      return;
    }
    setSubmitting(true);
    try {
      const next = await invoke<VaultStatus>("init_new_vault", { passphrase });
      setPassphrase("");
      setConfirmPassphrase("");
      onUnlocked(next);
    } catch (err) {
      setErrorMsg(typeof err === "string" ? err : "Failed to initialize vault.");
    } finally {
      setSubmitting(false);
    }
  };

  const handleUnlock = async (e: React.FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    if (!passphrase) {
      setErrorMsg("Enter your vault passphrase.");
      return;
    }
    setSubmitting(true);
    try {
      const next = await invoke<VaultStatus>("unlock_vault", { passphrase });
      if (next.state === "unlocked") {
        setPassphrase("");
        onUnlocked(next);
      } else {
        setErrorMsg("Vault could not be unlocked.");
      }
    } catch (err) {
      setErrorMsg(typeof err === "string" ? err : "Incorrect vault passphrase.");
    } finally {
      setSubmitting(false);
    }
  };

  const handleStartFresh = async (e: React.FormEvent) => {
    e.preventDefault();
    setFreshError(null);
    if (freshConfirmation.trim() !== "START FRESH") {
      setFreshError('Type START FRESH exactly to confirm archiving your existing files.');
      return;
    }
    if (freshPassphrase.length < 8) {
      setFreshError("Please choose a new passphrase of at least 8 characters.");
      return;
    }
    if (freshPassphrase !== freshConfirmPassphrase) {
      setFreshError("New passphrases do not match.");
      return;
    }
    if (!freshAckNoRecovery) {
      setFreshError("Please acknowledge that there is no passphrase recovery.");
      return;
    }

    setFreshSubmitting(true);
    try {
      const next = await invoke<VaultStatus>("start_fresh_archive", {
        confirmation: freshConfirmation.trim(),
        passphrase: freshPassphrase,
      });
      setFreshPassphrase("");
      setFreshConfirmPassphrase("");
      setFreshConfirmation("");
      onUnlocked(next);
    } catch (err) {
      if (err === "VAULT_BUSY") {
        setFreshError(
          "Another process (such as Chrome's native extension host) currently holds a lock on the vault. Close your browser windows and try again."
        );
      } else {
        setFreshError(typeof err === "string" ? err : "Failed to archive and start fresh.");
      }
    } finally {
      setFreshSubmitting(false);
    }
  };

  return (
    <div className="min-h-screen w-screen bg-[var(--bg-color)] text-[var(--text-color)] flex items-center justify-center p-4 sm:p-6 overflow-y-auto">
      <div className="w-full max-w-lg rounded-3xl border border-[var(--border-color)] bg-[var(--card-bg)] shadow-2xl p-6 sm:p-8 space-y-6">
        {/* Header */}
        <div className="flex items-start gap-4">
          <div
            className={`w-12 h-12 rounded-2xl flex items-center justify-center shrink-0 border ${
              isFatal
                ? "bg-rose-500/15 border-rose-500/30 text-rose-400"
                : isNeedsSetup
                ? "bg-violet-500/15 border-violet-500/30 text-violet-400"
                : "bg-amber-500/15 border-amber-500/30 text-amber-400"
            }`}
          >
            {isFatal ? (
              <ShieldAlert className="w-6 h-6" />
            ) : isNeedsSetup ? (
              <ShieldCheck className="w-6 h-6" />
            ) : (
              <Lock className="w-6 h-6" />
            )}
          </div>
          <div>
            <h1 className="text-xl font-bold text-[var(--text-color)]">
              {isNeedsSetup
                ? "Create Your Encrypted Vault"
                : isFatal
                ? "Vault Requires Attention"
                : "LifeMirror Vault Locked"}
            </h1>
            <p className="text-xs text-[var(--text-muted)] mt-1 leading-relaxed">
              {isNeedsSetup
                ? "All activity logs, notes, and reflections are encrypted locally with SQLCipher + Argon2id before touching disk."
                : isMissingMeta
                ? "Your encrypted database exists, but its .vault_meta.json key metadata file is missing. Restore your backed-up metadata file or archive and start fresh below."
                : isPendingRecovery
                ? "A previous passphrase change was interrupted before finishing. Enter your new (or previous) passphrase to safely complete recovery."
                : isFatal
                ? status.error || "The local encrypted vault encountered a startup error."
                : "Enter your vault passphrase to decrypt your local timeline and resume tracking."}
            </p>
          </div>
        </div>

        {/* Fatal / Missing Meta / Rekey Recovery Callout */}
        {(isFatal || isMissingMeta || isPendingRecovery) && (
          <div
            className={`rounded-2xl p-3.5 text-xs border flex items-start gap-2.5 ${
              isPendingRecovery
                ? "bg-amber-500/10 border-amber-500/30 text-amber-300"
                : "bg-rose-500/10 border-rose-500/30 text-rose-300"
            }`}
          >
            <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
            <div className="space-y-1">
              {isMissingMeta && (
                <p>
                  LifeMirror never resets or deletes your existing database automatically.
                  If you backed up <code className="font-mono">.vault_meta.json</code>, restore it to your data directory and relaunch.
                </p>
              )}
              {isPendingRecovery && (
                <p>
                  Both recovery metadata and your existing database are preserved intact until the matching passphrase verifies ownership.
                </p>
              )}
              {isFatal && status.error && (
                <p className="font-mono break-words">{status.error}</p>
              )}
            </div>
          </div>
        )}

        {/* Primary Form: Setup OR Unlock */}
        {isNeedsSetup ? (
          <form onSubmit={handleInitNewVault} className="space-y-4">
            <div>
              <label className="block text-xs font-semibold text-[var(--text-color)] mb-1.5">
                Vault Passphrase
              </label>
              <div className="relative">
                <input
                  type={showPassphrase ? "text" : "password"}
                  value={passphrase}
                  onChange={(e) => setPassphrase(e.target.value)}
                  placeholder="At least 8 characters..."
                  autoFocus
                  className="w-full rounded-xl bg-[var(--bg-color)] border border-[var(--border-color)] px-3.5 py-2.5 pr-10 text-sm text-[var(--text-color)] focus:outline-none focus:border-violet-500"
                />
                <button
                  type="button"
                  onClick={() => setShowPassphrase((v) => !v)}
                  className="absolute right-3 top-1/2 -translate-y-1/2 text-[var(--text-muted)] hover:text-[var(--text-color)] cursor-pointer"
                  aria-label="Toggle passphrase visibility"
                >
                  {showPassphrase ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                </button>
              </div>
              <div className="mt-2 space-y-1">
                <div className="flex items-center justify-between text-[11px]">
                  <span className="text-[var(--text-muted)]">{setupStrength.hint}</span>
                  <span className="font-semibold text-[var(--text-color)]">{setupStrength.label}</span>
                </div>
                <div className="h-1.5 w-full rounded-full bg-zinc-500/20 overflow-hidden">
                  <div
                    className={`h-full transition-all duration-200 ${setupStrength.colorClass}`}
                    style={{ width: setupStrength.barWidth }}
                  />
                </div>
              </div>
            </div>

            <div>
              <label className="block text-xs font-semibold text-[var(--text-color)] mb-1.5">
                Confirm Passphrase
              </label>
              <input
                type={showPassphrase ? "text" : "password"}
                value={confirmPassphrase}
                onChange={(e) => setConfirmPassphrase(e.target.value)}
                placeholder="Re-enter your passphrase"
                className="w-full rounded-xl bg-[var(--bg-color)] border border-[var(--border-color)] px-3.5 py-2.5 text-sm text-[var(--text-color)] focus:outline-none focus:border-violet-500"
              />
            </div>

            <label className="flex items-start gap-2.5 p-3 rounded-xl bg-amber-500/10 border border-amber-500/25 cursor-pointer text-xs text-[var(--text-color)]">
              <input
                type="checkbox"
                checked={ackNoRecovery}
                onChange={(e) => setAckNoRecovery(e.target.checked)}
                className="mt-0.5 rounded accent-violet-600"
              />
              <span>
                <strong>No Passphrase Recovery:</strong> LifeMirror has no account or recovery servers. If I lose this passphrase and my OS credential store is unavailable, my encrypted database cannot be recovered.
              </span>
            </label>

            {errorMsg && (
              <div className="rounded-xl bg-rose-500/10 border border-rose-500/30 px-3.5 py-2.5 text-xs text-rose-400">
                {errorMsg}
              </div>
            )}

            <button
              type="submit"
              disabled={submitting}
              className="w-full py-3 rounded-xl bg-violet-600 hover:bg-violet-500 disabled:opacity-60 text-white font-semibold text-sm flex items-center justify-center gap-2 transition-colors cursor-pointer"
            >
              {submitting ? (
                <>
                  <Loader2 className="w-4 h-4 animate-spin" />
                  <span>Deriving key & creating vault...</span>
                </>
              ) : (
                <>
                  <KeyRound className="w-4 h-4" />
                  <span>Initialize Encrypted Vault</span>
                </>
              )}
            </button>
          </form>
        ) : (
          !isFatal && (
            <form onSubmit={handleUnlock} className="space-y-4">
              <div>
                <label className="block text-xs font-semibold text-[var(--text-color)] mb-1.5">
                  Vault Passphrase
                </label>
                <div className="relative">
                  <input
                    type={showPassphrase ? "text" : "password"}
                    value={passphrase}
                    onChange={(e) => setPassphrase(e.target.value)}
                    placeholder="Enter vault passphrase..."
                    autoFocus
                    className="w-full rounded-xl bg-[var(--bg-color)] border border-[var(--border-color)] px-3.5 py-2.5 pr-10 text-sm text-[var(--text-color)] focus:outline-none focus:border-violet-500"
                  />
                  <button
                    type="button"
                    onClick={() => setShowPassphrase((v) => !v)}
                    className="absolute right-3 top-1/2 -translate-y-1/2 text-[var(--text-muted)] hover:text-[var(--text-color)] cursor-pointer"
                    aria-label="Toggle passphrase visibility"
                  >
                    {showPassphrase ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                  </button>
                </div>
              </div>

              {errorMsg && (
                <div className="rounded-xl bg-rose-500/10 border border-rose-500/30 px-3.5 py-2.5 text-xs text-rose-400">
                  {errorMsg}
                </div>
              )}

              <button
                type="submit"
                disabled={submitting}
                className="w-full py-3 rounded-xl bg-violet-600 hover:bg-violet-500 disabled:opacity-60 text-white font-semibold text-sm flex items-center justify-center gap-2 transition-colors cursor-pointer"
              >
                {submitting ? (
                  <>
                    <Loader2 className="w-4 h-4 animate-spin" />
                    <span>Unlocking vault...</span>
                  </>
                ) : (
                  <>
                    <KeyRound className="w-4 h-4" />
                    <span>Unlock Vault</span>
                  </>
                )}
              </button>
            </form>
          )
        )}

        {/* Explicit Escape Hatch: Start Fresh (Archive Existing Files) */}
        {!isNeedsSetup && (
          <div className="pt-4 border-t border-[var(--border-color)]">
            <button
              type="button"
              onClick={() => setShowStartFresh((v) => !v)}
              className="text-xs font-medium text-[var(--text-muted)] hover:text-rose-400 flex items-center gap-1.5 transition-colors cursor-pointer"
            >
              <Archive className="w-3.5 h-3.5" />
              <span>
                {showStartFresh
                  ? "Hide archive & start fresh"
                  : "Forgot passphrase? Start fresh (archive existing files)"}
              </span>
            </button>

            {showStartFresh && (
              <form
                onSubmit={handleStartFresh}
                className="mt-4 p-4 rounded-2xl border border-rose-500/30 bg-rose-500/5 space-y-3"
              >
                <p className="text-xs text-[var(--text-muted)] leading-relaxed">
                  Existing database files, sidecars, <code className="font-mono">.vault_key*</code>, and{" "}
                  <code className="font-mono">.vault_meta*</code> will be preserved safely in{" "}
                  <code className="font-mono">.archive.&lt;timestamp&gt;</code> files — nothing is deleted.
                  A fresh encrypted vault will then be initialized with your new passphrase.
                </p>

                <div>
                  <label className="block text-[11px] font-semibold text-rose-300 mb-1">
                    Type <code className="font-mono">START FRESH</code> to confirm
                  </label>
                  <input
                    type="text"
                    value={freshConfirmation}
                    onChange={(e) => setFreshConfirmation(e.target.value)}
                    placeholder="START FRESH"
                    className="w-full rounded-xl bg-[var(--bg-color)] border border-rose-500/30 px-3 py-2 text-xs font-mono text-[var(--text-color)] focus:outline-none focus:border-rose-500"
                  />
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5">
                  <div>
                    <label className="block text-[11px] font-medium text-[var(--text-muted)] mb-1">
                      New Passphrase
                    </label>
                    <input
                      type="password"
                      value={freshPassphrase}
                      onChange={(e) => setFreshPassphrase(e.target.value)}
                      placeholder="Min 8 characters"
                      className="w-full rounded-xl bg-[var(--bg-color)] border border-[var(--border-color)] px-3 py-2 text-xs text-[var(--text-color)] focus:outline-none focus:border-violet-500"
                    />
                  </div>
                  <div>
                    <label className="block text-[11px] font-medium text-[var(--text-muted)] mb-1">
                      Confirm Passphrase
                    </label>
                    <input
                      type="password"
                      value={freshConfirmPassphrase}
                      onChange={(e) => setFreshConfirmPassphrase(e.target.value)}
                      placeholder="Re-enter passphrase"
                      className="w-full rounded-xl bg-[var(--bg-color)] border border-[var(--border-color)] px-3 py-2 text-xs text-[var(--text-color)] focus:outline-none focus:border-violet-500"
                    />
                  </div>
                </div>

                <div className="flex items-center justify-between text-[11px]">
                  <span className="text-[var(--text-muted)]">{freshStrength.hint}</span>
                  <span className="font-semibold text-[var(--text-color)]">{freshStrength.label}</span>
                </div>

                <label className="flex items-start gap-2 text-[11px] text-[var(--text-muted)] cursor-pointer">
                  <input
                    type="checkbox"
                    checked={freshAckNoRecovery}
                    onChange={(e) => setFreshAckNoRecovery(e.target.checked)}
                    className="mt-0.5 rounded accent-rose-600"
                  />
                  <span>I understand the new passphrase cannot be recovered if lost.</span>
                </label>

                {freshError && (
                  <div className="rounded-xl bg-rose-500/15 border border-rose-500/30 px-3 py-2 text-xs text-rose-300">
                    {freshError}
                  </div>
                )}

                <button
                  type="submit"
                  disabled={
                    freshSubmitting || freshConfirmation.trim() !== "START FRESH"
                  }
                  className="w-full py-2.5 rounded-xl bg-rose-600 hover:bg-rose-500 disabled:opacity-50 text-white font-semibold text-xs flex items-center justify-center gap-2 transition-colors cursor-pointer"
                >
                  {freshSubmitting ? (
                    <>
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                      <span>Archiving & Creating Fresh Vault...</span>
                    </>
                  ) : (
                    <>
                      <Archive className="w-3.5 h-3.5" />
                      <span>Archive Existing Vault & Start Fresh</span>
                    </>
                  )}
                </button>
              </form>
            )}
          </div>
        )}
      </div>
    </div>
  );
};
