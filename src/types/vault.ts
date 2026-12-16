export type VaultSessionKind =
  | "needs_setup"
  | "locked"
  | "unlocked"
  | "busy"
  | "fatal_error";

export type VaultLockReason =
  | "passphrase_required"
  | "missing_meta"
  | "pending_rekey_recovery";

export type RekeyRecoveryNotice =
  | "rolled_back_pending_meta"
  | "promoted_pending_meta"
  | "cleared_interrupted_rekey_flag";

export interface VaultStatus {
  state: VaultSessionKind;
  lock_reason: VaultLockReason | null;
  has_pending_meta: boolean;
  is_legacy: boolean;
  rekey_confirmed: boolean;
  recovery_notice: RekeyRecoveryNotice | null;
  error: string | null;
  has_legacy_key_files: boolean;
  cleanable_artifacts: string[];
  manual_archive_files: string[];
}

export interface VaultMetaExport {
  filename: string;
  json: string;
  meta_path: string;
}

export interface CleanupReport {
  deleted: string[];
  failed: string[];
  remaining_manual: string[];
}

export interface VaultConfig {
  require_password_on_launch: boolean;
  remember_in_keyring: boolean;
  idle_lock_minutes: number;
  lock_on_sleep: boolean;
}

export interface PlatformLockCapabilities {
  os_idle_monitor: boolean;
  os_session_lock_monitor: boolean;
}

export interface PassphraseStrength {
  score: 0 | 1 | 2 | 3 | 4;
  label: "Too short" | "Weak" | "Fair" | "Good" | "Strong";
  colorClass: string;
  barWidth: string;
  hint: string;
}

export function evaluatePassphraseStrength(passphrase: string): PassphraseStrength {
  if (!passphrase || passphrase.length < 8) {
    return {
      score: 0,
      label: "Too short",
      colorClass: "bg-rose-500",
      barWidth: passphrase.length === 0 ? "0%" : "18%",
      hint: "Use at least 8 characters (12+ recommended).",
    };
  }

  let variety = 0;
  if (/[a-z]/.test(passphrase)) variety += 1;
  if (/[A-Z]/.test(passphrase)) variety += 1;
  if (/[0-9]/.test(passphrase)) variety += 1;
  if (/[^A-Za-z0-9]/.test(passphrase)) variety += 1;

  let pts = 0;
  if (passphrase.length >= 8) pts += 1;
  if (passphrase.length >= 12) pts += 1;
  if (passphrase.length >= 16) pts += 1;
  if (variety >= 3) pts += 1;
  if (variety >= 4 && passphrase.length >= 14) pts += 1;

  if (pts <= 1) {
    return {
      score: 1,
      label: "Weak",
      colorClass: "bg-orange-500",
      barWidth: "35%",
      hint: "Add more words, numbers, or symbols.",
    };
  }
  if (pts === 2) {
    return {
      score: 2,
      label: "Fair",
      colorClass: "bg-amber-500",
      barWidth: "58%",
      hint: "Longer passphrases are much harder to crack.",
    };
  }
  if (pts === 3) {
    return {
      score: 3,
      label: "Good",
      colorClass: "bg-emerald-500",
      barWidth: "80%",
      hint: "Strong enough for everyday local vault protection.",
    };
  }
  return {
    score: 4,
    label: "Strong",
    colorClass: "bg-emerald-400",
    barWidth: "100%",
    hint: "Excellent entropy.",
  };
}

export function downloadVaultMetaExport(metaExport: VaultMetaExport): void {
  const blob = new Blob([metaExport.json], { type: "application/json;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = metaExport.filename || "lifemirror-vault-meta.json";
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
