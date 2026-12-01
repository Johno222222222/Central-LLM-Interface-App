import { isTauri } from "../api";

/// Yes/No answers from `window.confirm` and `dialog.ask` are promises in the
/// desktop webview. A still-pending promise is not a yes.
export async function askDelete(message: string): Promise<boolean> {
  return askConfirm(message, "Delete chat");
}

export async function askConfirm(message: string, title: string): Promise<boolean> {
  if (isTauri()) {
    const { ask } = await import("@tauri-apps/plugin-dialog");
    return ask(message, { title, kind: "warning" });
  }
  return window.confirm(message);
}

export async function deleteAfterYes(
  answer: boolean | Promise<boolean>,
  remove: () => Promise<void>,
): Promise<boolean> {
  if ((await answer) !== true) return false;
  await remove();
  return true;
}
