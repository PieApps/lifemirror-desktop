import React, { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import { invoke } from "@tauri-apps/api/core";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  Eye,
  EyeOff,
  KeyRound,
  Loader2,
  ShieldAlert,
  X,
} from "lucide-react";
import {
  downloadVaultMetaExport,
  evaluatePassphraseStrength,
  type VaultMetaExport,
  type VaultStatus,
} from "../types/vault";

interface SetPassphraseModalProps {
  isOpen: boolean;
  isLegacy: boolean;
  onClose: () => void;
  onSuccess: (nextStatus: VaultStatus) => void;
}

export const SetPassphraseModal: React.FC<SetPassphraseModalProps> = ({
  isOpen,
  isLegacy,
  onClose,
  onSuccess,
}) => {
  const [passphrase, setPassphrase] = useState("");
  const [confirmPassphrase, setConfirmPassphrase] = useState("");
  const [showPassphrase, setShowPassphrase] = useState(false);
  const [ackNoRecovery, setAckNoRecovery] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [busyLockGuidance, setBusyLockGuidance] = useState(false);
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [completedStatus, setCompletedStatus] = useState<VaultStatus | null>(null);
  const [exportSaved, setExportSaved] = useState(false);

  useEffect(() => {
    if (!isOpen) return;
    setPassphrase("");
    setConfirmPassphrase("");
    setShowPassphrase(false);
    setAckNoRecovery(false);
    setSubmitting(false);
    setBusyLockGuidance(false);
    setErrorMsg(null);
    setCompletedStatus(null);
    setExportSaved(false);
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen || submitting) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isOpen, submitting, onClose]);

  if (!isOpen) return null;

  const strength = evaluatePassphraseStrength(passphrase);

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    setErrorMsg(null);
    setBusyLockGuidance(false);

    if (passphrase.length < 8) {
      setErrorMsg("Please choose a passphrase of at least 8 characters.");
      return;
    }
    if (passphrase !== confirmPassphrase) {
      setErrorMsg("Passphrases do not match.");
      return;
    }
    if (!ackNoRecovery) {
      setErrorMsg("Please confirm that you understand there is no passphrase recovery.");
      return;
    }

    setSubmitting(true);
    try {
      const nextStatus = await invoke<VaultStatus>("set_or_rekey_passphrase", {
        passphrase,
      });
      setPassphrase("");
      setConfirmPassphrase("");
      setCompletedStatus(nextStatus);
      onSuccess(nextStatus);
    } catch (err) {
      const msg = typeof err === "string" ? err : "Failed to rekey vault.";
      if (msg === "VAULT_BUSY" || msg.includes("VAULT_BUSY")) {
        setBusyLockGuidance(true);
        setErrorMsg(
          "Vault rekey paused safely because another process (such as Chrome/Chromium running the LifeMirror browser extension) holds an active database lock. Your existing data and key were left completely untouched."
        );
      } else {
        setErrorMsg(msg);
      }
    } finally {
      setSubmitting(false);
    }
  };

  const handleExportMeta = async () => {
    try {
      const exported = await invoke<VaultMetaExport>("export_vault_meta");
      downloadVaultMetaExport(exported);
      setExportSaved(true);
    } catch (err) {
      setErrorMsg(typeof err === "string" ? err : "Failed to export .vault_meta.json");
    }
  };

  return createPortal(
    <div className="fixed inset-0 z-[100] flex items-center justify-center p-4">
      <div
        className="absolute inset-0 bg-black/50 backdrop-blur-sm"
        onClick={() => {
          if (!submitting) onClose();
        }}
      />

      <div className="relative w-full max-w-md rounded-2xl border border-[var(--border-color)] bg-[var(--card-bg)] dark:bg-zinc-900 p-6 shadow-2xl space-y-4">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-3">
            <div className="w-10 h-10 rounded-xl bg-violet-500/15 border border-violet-500/30 text-violet-400 flex items-center justify-center shrink-0">
              <KeyRound className="w-5 h-5" />
            </div>
            <div>
              <h3 className="text-base font-bold text-[var(--text-color)]">
                {isLegacy ? "Set Vault Passphrase" : "Overwrite Vault Passphrase"}
              </h3>
              <p className="text-[11px] text-[var(--text-muted)]">
                Re-encrypts your local SQLCipher database using Argon2id
              </p>
            </div>
          </div>
          {!submitting && (
            <button
              type="button"
              onClick={onClose}
              className="p-1.5 rounded-lg text-[var(--text-muted)] hover:text-[var(--text-color)] hover:bg-zinc-500/10 cursor-pointer"
            >
              <X className="w-4 h-4" />
            </button>
          )}
        </div>

        {completedStatus ? (
          <div className="space-y-4">
            <div className="rounded-xl bg-emerald-500/10 border border-emerald-500/30 p-3.5 text-xs text-emerald-300 flex items-start gap-2.5">
              <CheckCircle2 className="w-4 h-4 shrink-0 mt-0.5 text-emerald-400" />
              <div className="space-y-1">
                <p className="font-semibold text-emerald-200">
                  Vault rekeyed successfully!
                </p>
                <p className="text-[11px] text-emerald-300/90">
                  Your database is unlocked with your new passphrase. Back up your{" "}
                  <code className="font-mono">.vault_meta.json</code> metadata (non-secret salt & KDF settings) in case you ever need disaster recovery.
                </p>
              </div>
            </div>

            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={handleExportMeta}
                className="flex-1 py-2.5 px-3 rounded-xl border border-violet-500/30 bg-violet-500/10 hover:bg-violet-500/20 text-violet-300 text-xs font-semibold flex items-center justify-center gap-2 cursor-pointer"
              >
                <Download className="w-3.5 h-3.5" />
                <span>{exportSaved ? "Metadata Exported" : "Export .vault_meta.json"}</span>
              </button>
              <button
                type="button"
                onClick={onClose}
                className="px-5 py-2.5 rounded-xl bg-violet-600 hover:bg-violet-500 text-white text-xs font-semibold cursor-pointer"
              >
                Done
              </button>
            </div>
          </div>
        ) : (
          <form onSubmit={handleSubmit} className="space-y-4">
            <div>
              <label className="block text-xs font-semibold text-[var(--text-color)] mb-1.5">
                New Vault Passphrase
              </label>
              <div className="relative">
                <input
                  type={showPassphrase ? "text" : "password"}
                  value={passphrase}
                  onChange={(e) => setPassphrase(e.target.value)}
                  disabled={submitting}
                  placeholder="Minimum 8 characters..."
                  autoFocus
                  className="w-full rounded-xl bg-[var(--bg-color)] border border-[var(--border-color)] px-3.5 py-2.5 pr-10 text-sm text-[var(--text-color)] focus:outline-none focus:border-violet-500 disabled:opacity-60"
                />
                <button
                  type="button"
                  onClick={() => setShowPassphrase((v) => !v)}
                  className="absolute right-3 top-1/2 -translate-y-1/2 text-[var(--text-muted)] hover:text-[var(--text-color)] cursor-pointer"
                >
                  {showPassphrase ? <EyeOff className="w-4 h-4" /> : <Eye className="w-4 h-4" />}
                </button>
              </div>
              <div className="mt-2 space-y-1">
                <div className="flex items-center justify-between text-[11px]">
                  <span className="text-[var(--text-muted)]">{strength.hint}</span>
                  <span className="font-semibold text-[var(--text-color)]">{strength.label}</span>
                </div>
                <div className="h-1.5 w-full rounded-full bg-zinc-500/20 overflow-hidden">
                  <div
                    className={`h-full transition-all duration-200 ${strength.colorClass}`}
                    style={{ width: strength.barWidth }}
                  />
                </div>
              </div>
            </div>

            <div>
              <label className="block text-xs font-semibold text-[var(--text-color)] mb-1.5">
                Confirm New Passphrase
              </label>
              <input
                type={showPassphrase ? "text" : "password"}
                value={confirmPassphrase}
                onChange={(e) => setConfirmPassphrase(e.target.value)}
                disabled={submitting}
                placeholder="Re-enter your passphrase"
                className="w-full rounded-xl bg-[var(--bg-color)] border border-[var(--border-color)] px-3.5 py-2.5 text-sm text-[var(--text-color)] focus:outline-none focus:border-violet-500 disabled:opacity-60"
              />
            </div>

            <label className="flex items-start gap-2.5 p-3 rounded-xl bg-amber-500/10 border border-amber-500/25 cursor-pointer text-xs text-[var(--text-color)]">
              <input
                type="checkbox"
                checked={ackNoRecovery}
                disabled={submitting}
                onChange={(e) => setAckNoRecovery(e.target.checked)}
                className="mt-0.5 rounded accent-violet-600"
              />
              <span>
                <strong>No Passphrase Recovery:</strong> LifeMirror cannot reset or recover forgotten passphrases. Old legacy key files will remain untouched until you verify this passphrase in Settings.
              </span>
            </label>

            {busyLockGuidance && (
              <div className="rounded-xl bg-amber-500/15 border border-amber-500/35 p-3 text-xs text-amber-200 space-y-1.5">
                <div className="flex items-center gap-1.5 font-semibold">
                  <ShieldAlert className="w-4 h-4 text-amber-400 shrink-0" />
                  <span>Close Browser Windows to Rekey</span>
                </div>
                <p className="text-[11px] leading-relaxed text-amber-200/90">
                  Close Chrome, Chromium, Edge, or Brave windows using the LifeMirror browser extension, wait 1–2 seconds, then click Retry below.
                </p>
              </div>
            )}

            {errorMsg && (
              <div className="rounded-xl bg-rose-500/10 border border-rose-500/30 px-3.5 py-2.5 text-xs text-rose-400 flex items-start gap-2">
                <AlertTriangle className="w-4 h-4 shrink-0 mt-0.5" />
                <span>{errorMsg}</span>
              </div>
            )}

            <div className="flex items-center gap-2 pt-1">
              <button
                type="button"
                disabled={submitting}
                onClick={onClose}
                className="px-4 py-2.5 rounded-xl border border-[var(--border-color)] text-xs font-semibold text-[var(--text-muted)] hover:text-[var(--text-color)] cursor-pointer disabled:opacity-50"
              >
                Cancel
              </button>
              <button
                type="submit"
                disabled={submitting}
                className="flex-1 py-2.5 rounded-xl bg-violet-600 hover:bg-violet-500 disabled:opacity-60 text-white text-xs font-semibold flex items-center justify-center gap-2 cursor-pointer"
              >
                {submitting ? (
                  <>
                    <Loader2 className="w-3.5 h-3.5 animate-spin" />
                    <span>Rekeying encrypted vault...</span>
                  </>
                ) : busyLockGuidance ? (
                  <span>Retry Rekey</span>
                ) : (
                  <span>Apply Passphrase</span>
                )}
              </button>
            </div>
          </form>
        )}
      </div>
    </div>,
    document.body
  );
};
