/** A button in the message; pressing it closes the message. */
export type ToastAction = { label: string; run: () => void };
export type Toast = { id: number; message: string; kind: "info" | "error"; action?: ToastAction };

export const toasts = $state<Toast[]>([]);
let next = 1;

export function toast(message: string, kind: "info" | "error" = "info", action?: ToastAction): number {
  const id = next++;
  toasts.push({ id, message, kind, action });
  setTimeout(() => dismiss(id), action ? 15000 : kind === "error" ? 9000 : 4000);
  return id;
}

export function dismiss(id: number) {
  const i = toasts.findIndex((t) => t.id === id);
  if (i >= 0) toasts.splice(i, 1);
}
