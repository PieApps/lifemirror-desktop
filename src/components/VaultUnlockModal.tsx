import React, { useId, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import {
  AlertTriangle,
  Archive,
  ChevronRight,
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
  type PassphraseStrength,
  type VaultStatus,
} from "../types/vault";

interface PassphraseStrengthMeterProps {
  id?: string;
  strength: PassphraseStrength;
  showStrength: boolean;
}

/** Displays passphrase guidance and, once typing begins, the strength indicator bar. */
const PassphraseStrengthMeter: React.FC<PassphraseStrengthMeterProps> = ({
  id,
  strength,
  showStrength,
}) => (
  <div id={id} className="space-y-1">
    <div className="flex items-center justify-between text-[11px]">
      <span className="text-[var(--text-muted)]">{strength.hint}</span>
      {showStrength && (
        <span className="font-semibold text-[var(--text-color)]">{strength.label}</span>
      )}
    </div>
    {showStrength && (
      <div className="h-1.5 w-full rounded-full bg-zinc-500/20 overflow-hidden">
        <div
          className={`h-full transition-all duration-200 ${strength.colorClass}`}
          style={{ width: strength.barWidth }}
        />
      </div>
    )}
  </div>
);

const getInputFocusClasses = (isInvalid: boolean): string =>
  isInvalid
    ? "border-rose-500 focus:border-rose-400 focus-visible:ring-2 focus-visible:ring-rose-500/40"
    : "border-[var(--border-color)] focus:border-violet-500 focus-visible:ring-2 focus-visible:ring-violet-500/40";

const joinDescribedBy = (
  ...ids: Array<string | false | null | undefined>
): string | undefined => {
  const valid = ids.filter((id): id is string => Boolean(id));
  return valid.length ? valid.join(" ") : undefined;
};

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
  const isAnomalousMissingDb =
    isFatal && Boolean(status.error?.toLowerCase().includes("missing database"));

  const baseId = useId();
  const startFreshSectionId = `${baseId}-start-fresh`;
  const setupPassId = `${baseId}-setup-pass`;
  const setupConfirmId = `${baseId}-setup-confirm`;
  const setupHintId = `${baseId}-setup-hint`;
  const unlockPassId = `${baseId}-unlock-pass`;
  const primaryErrorId = `${baseId}-primary-error`;
  const freshConfirmId = `${baseId}-fresh-confirm`;
  const freshPassId = `${baseId}-fresh-pass`;
  const freshConfirmPassId = `${baseId}-fresh-confirm-pass`;
  const freshHintId = `${baseId}-fresh-hint`;
  const freshErrorId = `${baseId}-fresh-error`;

  const primaryPassInputRef = useRef<HTMLInputElement>(null);
  const setupConfirmInputRef = useRef<HTMLInputElement>(null);
  const setupAckRef = useRef<HTMLInputElement>(null);
  const freshConfirmInputRef = useRef<HTMLInputElement>(null);
  const freshPassInputRef = useRef<HTMLInputElement>(null);
  const freshConfirmPassInputRef = useRef<HTMLInputElement>(null);
  const freshAckRef = useRef<HTMLInputElement>(null);

  const [passphrase, setPassphrase] = useState("");
  const [confirmPassphrase, setConfirmPassphrase] = useState("");
  const [showPassphrase, setShowPassphrase] = useState(false);
  const [ackNoRecovery, setAckNoRecovery] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [primaryInvalidField, setPrimaryInvalidField] = useState<
    "passphrase" | "confirmPass" | "ack" | null
  >(null);

  // Explicit "Start fresh (archive existing files)" recovery / escape hatch
  const [showStartFresh, setShowStartFresh] = useState(isFatal || isMissingMeta);
  const [freshConfirmation, setFreshConfirmation] = useState("");
  const [freshPassphrase, setFreshPassphrase] = useState("");
  const [freshConfirmPassphrase, setFreshConfirmPassphrase] = useState("");
  const [showFreshPassphrase, setShowFreshPassphrase] = useState(false);
  const [freshAckNoRecovery, setFreshAckNoRecovery] = useState(false);
  const [freshSubmitting, setFreshSubmitting] = useState(false);
  const [freshError, setFreshError] = useState<string | null>(null);
  const [freshInvalidField, setFreshInvalidField] = useState<
    "confirm" | "passphrase" | "confirmPass" | "ack" | null
  >(null);

  const setupStrength = evaluatePassphraseStrength(passphrase);
  const freshStrength = evaluatePassphraseStrength(freshPassphrase);

  const clearPrimaryValidation = () => {
    if (errorMsg) setErrorMsg(null);
    if (primaryInvalidField) setPrimaryInvalidField(null);
  };

  const clearFreshValidation = () => {
    if (freshError) setFreshError(null);
    if (freshInvalidField) setFreshInvalidField(null);
  };

  const handleInitNewVault = async (e: React.FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setPrimaryInvalidField(null);
    if (passphrase.length < 8) {
      setErrorMsg("Please choose a passphrase of at least 8 characters.");
      setPrimaryInvalidField("passphrase");
      primaryPassInputRef.current?.focus();
      return;
    }
    if (passphrase !== confirmPassphrase) {
      setErrorMsg("Passphrases do not match.");
      setPrimaryInvalidField("confirmPass");
      setupConfirmInputRef.current?.focus();
      return;
    }
    if (!ackNoRecovery) {
      setErrorMsg("Please acknowledge that lost passphrases cannot be recovered.");
      setPrimaryInvalidField("ack");
      setupAckRef.current?.focus();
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
    setPrimaryInvalidField(null);
    if (!passphrase) {
      setErrorMsg("Enter your vault passphrase.");
      setPrimaryInvalidField("passphrase");
      primaryPassInputRef.current?.focus();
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
        setPrimaryInvalidField("passphrase");
        primaryPassInputRef.current?.focus();
      }
    } catch (err) {
      setErrorMsg(typeof err === "string" ? err : "Incorrect vault passphrase.");
      setPrimaryInvalidField("passphrase");
      primaryPassInputRef.current?.focus();
    } finally {
      setSubmitting(false);
    }
  };

  const handleStartFresh = async (e: React.FormEvent) => {
    e.preventDefault();
    setFreshError(null);
    setFreshInvalidField(null);
    if (freshConfirmation.trim() !== "START FRESH") {
      setFreshError('Type START FRESH exactly to confirm archiving your existing files.');
      setFreshInvalidField("confirm");
      freshConfirmInputRef.current?.focus();
      return;
    }
    if (freshPassphrase.length < 8) {
      setFreshError("Please choose a new passphrase of at least 8 characters.");
      setFreshInvalidField("passphrase");
      freshPassInputRef.current?.focus();
      return;
    }
    if (freshPassphrase !== freshConfirmPassphrase) {
      setFreshError("New passphrases do not match.");
      setFreshInvalidField("confirmPass");
      freshConfirmPassInputRef.current?.focus();
      return;
    }
    if (!freshAckNoRecovery) {
      setFreshError("Please acknowledge that there is no passphrase recovery.");
      setFreshInvalidField("ack");
      freshAckRef.current?.focus();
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
                ? "All activity, notes, and summaries are encrypted locally on your device before being saved."
                : isMissingMeta
                ? "Your encrypted database exists, but its .vault_meta.json recovery file is missing. Restore that file or archive and start fresh below."
                : isPendingRecovery
                ? "A previous passphrase change was interrupted before finishing. Enter your new (or previous) passphrase to safely complete recovery."
                : isAnomalousMissingDb
                ? "Your vault database file is missing, but existing backups or keys were found. LifeMirror paused so nothing gets overwritten."
                : isFatal
                ? "LifeMirror couldn't open your local vault. Your existing files have not been modified."
                : "Enter your passphrase to unlock your timeline and resume tracking."}
            </p>
          </div>
        </div>

        {/* Recovery / Missing Meta / Technical Details Callout */}
        {(isFatal || isMissingMeta || isPendingRecovery) && (
          <div className="space-y-2.5">
            {(isMissingMeta || isPendingRecovery || isAnomalousMissingDb) && (
              <div
                className={`rounded-2xl p-3.5 text-xs border flex items-start gap-2.5 ${
                  isPendingRecovery || isAnomalousMissingDb
                    ? "bg-amber-500/10 border-amber-500/30 text-amber-200"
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
                  {isAnomalousMissingDb && (
                    <p>
                      <strong>Want to recover old data?</strong> Restore your database backup file to your LifeMirror data folder and restart the app. Otherwise, safely start a new vault below.
                    </p>
                  )}
                </div>
              </div>
            )}

            {isFatal && status.error && (
              <details className="group rounded-xl border border-[var(--border-color)] bg-[var(--bg-color)]/50 px-3.5 py-2 text-xs">
                <summary className="cursor-pointer select-none font-medium text-[var(--text-muted)] hover:text-[var(--text-color)] flex items-center gap-1.5 list-none [&::-webkit-details-marker]:hidden">
                  <ChevronRight className="w-3.5 h-3.5 transition-transform group-open:rotate-90" />
                  <span>Technical details</span>
                </summary>
                <p className="mt-2 pt-2 border-t border-[var(--border-color)] font-mono text-[11px] text-[var(--text-muted)] break-words">
                  {status.error}
                </p>
              </details>
            )}
          </div>
        )}

        {/* Primary Form: Setup OR Unlock */}
        {isNeedsSetup ? (
          <form onSubmit={handleInitNewVault} className="space-y-4">
            <div>
              <label
                htmlFor={setupPassId}
                className="block text-xs font-semibold text-[var(--text-color)] mb-1.5"
              >
                Vault Passphrase
              </label>
              <div className="relative">
                <input
                  ref={primaryPassInputRef}
                  id={setupPassId}
                  type={showPassphrase ? "text" : "password"}
                  value={passphrase}
                  onChange={(e) => {
                    setPassphrase(e.target.value);
                    clearPrimaryValidation();
                  }}
                  autoComplete="new-password"
                  placeholder="At least 8 characters"
                  autoFocus
                  aria-invalid={primaryInvalidField === "passphrase"}
                  aria-describedby={joinDescribedBy(
                    setupHintId,
                    primaryInvalidField === "passphrase" && errorMsg && primaryErrorId
                  )}
                  className={`w-full rounded-xl bg-[var(--bg-color)] border px-3.5 py-2.5 pr-10 text-sm text-[var(--text-color)] focus:outline-none ${getInputFocusClasses(
                    primaryInvalidField === "passphrase"
                  )}`}
                />
                <button
                  type="button"
                  onClick={() => setShowPassphrase((v) => !v)}
                  className="absolute right-3 top-1/2 -translate-y-1/2 text-[var(--text-muted)] hover:text-[var(--text-color)] cursor-pointer"
                  aria-label={showPassphrase ? "Hide passphrase" : "Show passphrase"}
                  aria-pressed={showPassphrase}
                >
                  {showPassphrase ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                </button>
              </div>
              <div className="mt-2">
                <PassphraseStrengthMeter
                  id={setupHintId}
                  strength={setupStrength}
                  showStrength={passphrase.length > 0}
                />
              </div>
            </div>

            <div>
              <label
                htmlFor={setupConfirmId}
                className="block text-xs font-semibold text-[var(--text-color)] mb-1.5"
              >
                Confirm Passphrase
              </label>
              <input
                ref={setupConfirmInputRef}
                id={setupConfirmId}
                type={showPassphrase ? "text" : "password"}
                value={confirmPassphrase}
                onChange={(e) => {
                  setConfirmPassphrase(e.target.value);
                  clearPrimaryValidation();
                }}
                autoComplete="new-password"
                placeholder="Re-enter your passphrase"
                aria-invalid={primaryInvalidField === "confirmPass"}
                aria-describedby={joinDescribedBy(
                  primaryInvalidField === "confirmPass" && errorMsg && primaryErrorId
                )}
                className={`w-full rounded-xl bg-[var(--bg-color)] border px-3.5 py-2.5 text-sm text-[var(--text-color)] focus:outline-none ${getInputFocusClasses(
                  primaryInvalidField === "confirmPass"
                )}`}
              />
            </div>

            <label className="flex items-start gap-2.5 p-3 rounded-xl bg-amber-500/10 border border-amber-500/25 cursor-pointer text-xs text-[var(--text-color)]">
              <input
                ref={setupAckRef}
                type="checkbox"
                checked={ackNoRecovery}
                onChange={(e) => {
                  setAckNoRecovery(e.target.checked);
                  clearPrimaryValidation();
                }}
                aria-invalid={primaryInvalidField === "ack"}
                aria-describedby={joinDescribedBy(
                  primaryInvalidField === "ack" && errorMsg && primaryErrorId
                )}
                className="mt-0.5 rounded accent-violet-600"
              />
              <span>
                <strong>No Passphrase Recovery:</strong> LifeMirror has no account or recovery servers. If I lose this passphrase and my system keychain is unavailable, my encrypted database cannot be recovered.
              </span>
            </label>

            {errorMsg && (
              <div
                id={primaryErrorId}
                role="alert"
                className="rounded-xl bg-rose-500/10 border border-rose-500/30 px-3.5 py-2.5 text-xs text-rose-400"
              >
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
                  <span>Creating encrypted vault...</span>
                </>
              ) : (
                <>
                  <KeyRound className="w-4 h-4" />
                  <span>Create Encrypted Vault</span>
                </>
              )}
            </button>
          </form>
        ) : (
          !isFatal && (
            <form onSubmit={handleUnlock} className="space-y-4">
              <div>
                <label
                  htmlFor={unlockPassId}
                  className="block text-xs font-semibold text-[var(--text-color)] mb-1.5"
                >
                  Vault Passphrase
                </label>
                <div className="relative">
                  <input
                    ref={primaryPassInputRef}
                    id={unlockPassId}
                    type={showPassphrase ? "text" : "password"}
                    value={passphrase}
                    onChange={(e) => {
                      setPassphrase(e.target.value);
                      clearPrimaryValidation();
                    }}
                    autoComplete="current-password"
                    placeholder="Enter vault passphrase"
                    autoFocus
                    aria-invalid={primaryInvalidField === "passphrase"}
                    aria-describedby={joinDescribedBy(
                      primaryInvalidField === "passphrase" && errorMsg && primaryErrorId
                    )}
                    className={`w-full rounded-xl bg-[var(--bg-color)] border px-3.5 py-2.5 pr-10 text-sm text-[var(--text-color)] focus:outline-none ${getInputFocusClasses(
                      primaryInvalidField === "passphrase"
                    )}`}
                  />
                  <button
                    type="button"
                    onClick={() => setShowPassphrase((v) => !v)}
                    className="absolute right-3 top-1/2 -translate-y-1/2 text-[var(--text-muted)] hover:text-[var(--text-color)] cursor-pointer"
                    aria-label={showPassphrase ? "Hide passphrase" : "Show passphrase"}
                    aria-pressed={showPassphrase}
                  >
                    {showPassphrase ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                  </button>
                </div>
              </div>

              {errorMsg && (
                <div
                  id={primaryErrorId}
                  role="alert"
                  className="rounded-xl bg-rose-500/10 border border-rose-500/30 px-3.5 py-2.5 text-xs text-rose-400"
                >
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

        {/* Explicit Escape Hatch / Fatal Recovery: Start Fresh (Archive Existing Files) */}
        {!isNeedsSetup && (
          <div className="pt-4 border-t border-[var(--border-color)]">
            {!isFatal && (
              <button
                type="button"
                aria-expanded={showStartFresh}
                aria-controls={startFreshSectionId}
                onClick={() => setShowStartFresh((v) => !v)}
                className="text-xs font-medium text-[var(--text-muted)] hover:text-[var(--text-color)] flex items-center gap-1.5 transition-colors cursor-pointer"
              >
                <Archive className="w-3.5 h-3.5" />
                <span>
                  {showStartFresh
                    ? "Hide start fresh options"
                    : "Forgot passphrase? Start fresh (archive existing files)"}
                </span>
              </button>
            )}

            {(isFatal || showStartFresh) && (
              <form
                id={startFreshSectionId}
                onSubmit={handleStartFresh}
                className={`${isFatal ? "" : "mt-4 "}p-4 rounded-2xl border border-[var(--border-color)] bg-[var(--bg-color)]/40 space-y-3.5`}
              >
                <div className="space-y-1">
                  <h2 className="text-xs font-semibold text-[var(--text-color)] flex items-center gap-1.5">
                    <Archive className="w-3.5 h-3.5 text-rose-400" />
                    <span>Archive existing files &amp; start fresh</span>
                  </h2>
                  <p className="text-xs text-[var(--text-muted)] leading-relaxed">
                    Your existing vault files will be moved to an archive folder (nothing is deleted), then a new encrypted vault will be created.
                  </p>
                </div>

                <div>
                  <label
                    htmlFor={freshConfirmId}
                    className="block text-xs font-medium text-[var(--text-color)] mb-1"
                  >
                    Type <code className="font-mono text-rose-300">START FRESH</code> to confirm
                  </label>
                  <input
                    ref={freshConfirmInputRef}
                    id={freshConfirmId}
                    type="text"
                    value={freshConfirmation}
                    onChange={(e) => {
                      setFreshConfirmation(e.target.value);
                      clearFreshValidation();
                    }}
                    placeholder="Enter confirmation phrase"
                    autoComplete="off"
                    autoCorrect="off"
                    autoCapitalize="characters"
                    spellCheck={false}
                    aria-invalid={freshInvalidField === "confirm"}
                    aria-describedby={joinDescribedBy(
                      freshInvalidField === "confirm" && freshError && freshErrorId
                    )}
                    className={`w-full rounded-xl bg-[var(--bg-color)] border px-3 py-2 text-xs font-mono text-[var(--text-color)] focus:outline-none ${getInputFocusClasses(
                      freshInvalidField === "confirm"
                    )}`}
                  />
                </div>

                <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
                  <div>
                    <label
                      htmlFor={freshPassId}
                      className="block text-xs font-medium text-[var(--text-color)] mb-1"
                    >
                      New Passphrase
                    </label>
                    <div className="relative">
                      <input
                        ref={freshPassInputRef}
                        id={freshPassId}
                        type={showFreshPassphrase ? "text" : "password"}
                        value={freshPassphrase}
                        onChange={(e) => {
                          setFreshPassphrase(e.target.value);
                          clearFreshValidation();
                        }}
                        autoComplete="new-password"
                        placeholder="At least 8 characters"
                        aria-describedby={joinDescribedBy(
                          freshHintId,
                          freshInvalidField === "passphrase" && freshError && freshErrorId
                        )}
                        aria-invalid={freshInvalidField === "passphrase"}
                        className={`w-full rounded-xl bg-[var(--bg-color)] border px-3 py-2 pr-9 text-xs text-[var(--text-color)] focus:outline-none ${getInputFocusClasses(
                          freshInvalidField === "passphrase"
                        )}`}
                      />
                      <button
                        type="button"
                        onClick={() => setShowFreshPassphrase((v) => !v)}
                        className="absolute right-2.5 top-1/2 -translate-y-1/2 text-[var(--text-muted)] hover:text-[var(--text-color)] cursor-pointer"
                        aria-label={showFreshPassphrase ? "Hide new passphrase" : "Show new passphrase"}
                        aria-pressed={showFreshPassphrase}
                      >
                        {showFreshPassphrase ? (
                          <EyeOff className="w-3.5 h-3.5" />
                        ) : (
                          <Eye className="w-3.5 h-3.5" />
                        )}
                      </button>
                    </div>
                  </div>
                  <div>
                    <label
                      htmlFor={freshConfirmPassId}
                      className="block text-xs font-medium text-[var(--text-color)] mb-1"
                    >
                      Confirm Passphrase
                    </label>
                    <input
                      ref={freshConfirmPassInputRef}
                      id={freshConfirmPassId}
                      type={showFreshPassphrase ? "text" : "password"}
                      value={freshConfirmPassphrase}
                      onChange={(e) => {
                        setFreshConfirmPassphrase(e.target.value);
                        clearFreshValidation();
                      }}
                      autoComplete="new-password"
                      placeholder="Re-enter passphrase"
                      aria-invalid={freshInvalidField === "confirmPass"}
                      aria-describedby={joinDescribedBy(
                        freshInvalidField === "confirmPass" && freshError && freshErrorId
                      )}
                      className={`w-full rounded-xl bg-[var(--bg-color)] border px-3 py-2 text-xs text-[var(--text-color)] focus:outline-none ${getInputFocusClasses(
                        freshInvalidField === "confirmPass"
                      )}`}
                    />
                  </div>
                </div>

                <PassphraseStrengthMeter
                  id={freshHintId}
                  strength={freshStrength}
                  showStrength={freshPassphrase.length > 0}
                />

                <label className="flex items-start gap-2 text-xs text-[var(--text-muted)] cursor-pointer">
                  <input
                    ref={freshAckRef}
                    type="checkbox"
                    checked={freshAckNoRecovery}
                    onChange={(e) => {
                      setFreshAckNoRecovery(e.target.checked);
                      clearFreshValidation();
                    }}
                    aria-invalid={freshInvalidField === "ack"}
                    aria-describedby={joinDescribedBy(
                      freshInvalidField === "ack" && freshError && freshErrorId
                    )}
                    className="mt-0.5 rounded accent-rose-600"
                  />
                  <span>I understand the new passphrase cannot be recovered if lost.</span>
                </label>

                {freshError && (
                  <div
                    id={freshErrorId}
                    role="alert"
                    className="rounded-xl bg-rose-500/15 border border-rose-500/30 px-3 py-2 text-xs text-rose-300"
                  >
                    {freshError}
                  </div>
                )}

                <button
                  type="submit"
                  disabled={freshSubmitting}
                  className="w-full py-2.5 rounded-xl bg-rose-600 hover:bg-rose-500 disabled:opacity-60 text-white font-semibold text-xs flex items-center justify-center gap-2 transition-colors cursor-pointer"
                >
                  {freshSubmitting ? (
                    <>
                      <Loader2 className="w-3.5 h-3.5 animate-spin" />
                      <span>Archiving &amp; Creating Fresh Vault...</span>
                    </>
                  ) : (
                    <>
                      <Archive className="w-3.5 h-3.5" />
                      <span>Archive Old Files &amp; Start Fresh Vault</span>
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
