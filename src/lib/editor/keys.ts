/** Which keys and fields the editor treats specially. */

const TYPED = ["text", "number", "search", "url", "color", "range"];

/** `element` when it is a field whose value changes while the user is still working on it. */
export function typingField(element: unknown): HTMLElement | null {
  const tag = (element as HTMLElement | null)?.tagName;
  const typed =
    tag === "TEXTAREA" || (tag === "INPUT" && TYPED.includes((element as HTMLInputElement).type));
  return typed ? (element as HTMLElement) : null;
}

/** Undo or redo for a key press; inside a text field the browser's own undo stays. */
export function historyKey(
  event: Pick<KeyboardEvent, "key" | "ctrlKey" | "shiftKey" | "altKey">,
  target: unknown,
): "undo" | "redo" | null {
  if (!event.ctrlKey || event.altKey) return null;
  const field = typingField(target);
  if (field && !["color", "range"].includes((field as HTMLInputElement).type)) return null;
  const key = event.key.toLowerCase();
  if (key === "z") return event.shiftKey ? "redo" : "undo";
  return key === "y" ? "redo" : null;
}
