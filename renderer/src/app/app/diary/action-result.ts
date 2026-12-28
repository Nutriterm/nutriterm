function macDialog(method: string, message: string) {
  if (window.nutritermWeb || !navigator.platform.startsWith("Mac")) return null;
  const bridge = window.__TAURI__?.core;
  if (!bridge) return null;
  return Promise.resolve().then(() => bridge.invoke<boolean>("local", { method, args: [message] }));
}

export async function confirmAction(message: string) {
  try {
    const native = macDialog("confirm", message);
    return native ? (await native) === true : window.confirm(message);
  } catch {
    alertIfFailed({ error: "Unable to confirm. No changes were made." });
    return false;
  }
}

export const errorMessage = (reason: unknown) => reason instanceof Error ? reason.message : String(reason);

/** Refused, because another program changed what the user was looking at.
 *  They have been told, so the same save may now go without `seen`. */
export function changedElsewhere(result: unknown): boolean {
  return Boolean((result as { changed?: boolean } | null)?.changed);
}

// Diary writes return { error } on failure. Keep the editor open so
// the user can correct the entry or retry without losing their draft.
export function alertIfFailed(result: unknown): boolean {
  const error =
    result && typeof result === "object" && "error" in result
      ? (result as { error?: unknown }).error
      : null;
  if (!error) return false;
  const native = macDialog("alert", String(error));
  if (native) void native.catch(() => window.alert(String(error)));
  else window.alert(String(error));
  return true;
}
