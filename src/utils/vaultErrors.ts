export const VAULT_LOCKED_DOM_EVENT = "lifemirror:vault-locked";
export const VAULT_CONFIG_CHANGED_DOM_EVENT = "lifemirror:vault-config-changed";

export function isVaultBusyError(err: unknown): boolean {
  const msg = typeof err === "string" ? err : err instanceof Error ? err.message : String(err ?? "");
  return msg.includes("VAULT_BUSY");
}

export function isVaultLockedError(err: unknown): boolean {
  const msg = typeof err === "string" ? err : err instanceof Error ? err.message : String(err ?? "");
  return msg.includes("VAULT_LOCKED");
}

export function isVaultBusyOrLockedError(err: unknown): boolean {
  return isVaultBusyError(err) || isVaultLockedError(err);
}

export function notifyVaultLocked(): void {
  if (typeof window !== "undefined") {
    window.dispatchEvent(new CustomEvent(VAULT_LOCKED_DOM_EVENT));
  }
}

export function handleVaultErrorSignal(err: unknown): boolean {
  if (isVaultLockedError(err)) {
    notifyVaultLocked();
    return true;
  }
  return isVaultBusyError(err);
}
