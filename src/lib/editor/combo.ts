/** Key combo builder logic: names follow the Rust key table (see `actions/keys.rs`). */

export const MAX_COMBO = 6;

/** Modifier names in the order they are pressed. */
const MODIFIER_ORDER = ["ctrl", "rctrl", "shift", "rshift", "alt", "ralt", "win", "rwin"];

const CODE_NAMES: Record<string, string> = {
  ControlLeft: "ctrl",
  ControlRight: "rctrl",
  ShiftLeft: "shift",
  ShiftRight: "rshift",
  AltLeft: "alt",
  AltRight: "ralt",
  MetaLeft: "win",
  MetaRight: "rwin",
  ContextMenu: "menu",
  Escape: "esc",
  Tab: "tab",
  Enter: "enter",
  NumpadEnter: "enter",
  Space: "space",
  Backspace: "backspace",
  CapsLock: "capslock",
  NumLock: "numlock",
  ScrollLock: "scrolllock",
  PrintScreen: "printscreen",
  Pause: "pause",
  Insert: "insert",
  Delete: "delete",
  Home: "home",
  End: "end",
  PageUp: "pageup",
  PageDown: "pagedown",
  ArrowLeft: "left",
  ArrowUp: "up",
  ArrowRight: "right",
  ArrowDown: "down",
  NumpadMultiply: "nummultiply",
  NumpadAdd: "numadd",
  NumpadSubtract: "numsubtract",
  NumpadDecimal: "numdecimal",
  NumpadDivide: "numdivide",
  Minus: "minus",
  Equal: "equals",
  Comma: "comma",
  Period: "period",
  Slash: "slash",
  Backslash: "backslash",
  Semicolon: "semicolon",
  Quote: "quote",
  Backquote: "backtick",
  BracketLeft: "lbracket",
  BracketRight: "rbracket",
  MediaPlayPause: "mediaplaypause",
  MediaTrackNext: "medianext",
  MediaTrackPrevious: "mediaprevious",
  MediaStop: "mediastop",
  AudioVolumeUp: "volumeup",
  AudioVolumeDown: "volumedown",
  AudioVolumeMute: "volumemute",
};

/** Whether the name is a modifier key (ctrl, shift, alt, win; left or right). */
export function isModifier(name: string): boolean {
  return MODIFIER_ORDER.includes(name);
}

/** Maps a `KeyboardEvent.code` to a key name of the Rust table, or null when unsupported. */
export function keyNameFromCode(code: string): string | null {
  const letter = /^Key([A-Z])$/.exec(code);
  if (letter) return letter[1].toLowerCase();
  const digit = /^Digit([0-9])$/.exec(code);
  if (digit) return digit[1];
  const fn = /^F([1-9]|1[0-9]|2[0-4])$/.exec(code);
  if (fn) return `f${fn[1]}`;
  const numpad = /^Numpad([0-9])$/.exec(code);
  if (numpad) return `num${numpad[1]}`;
  return CODE_NAMES[code] ?? null;
}

/** Adds a key keeping modifiers first (in press order) and the other keys after them. */
export function addKey(combo: readonly string[], name: string): string[] {
  if (combo.includes(name) || combo.length >= MAX_COMBO) return [...combo];
  const next = [...combo, name];
  const mods = next
    .filter(isModifier)
    .sort((a, b) => MODIFIER_ORDER.indexOf(a) - MODIFIER_ORDER.indexOf(b));
  return [...mods, ...next.filter((n) => !isModifier(n))];
}

export function removeKey(combo: readonly string[], name: string): string[] {
  return combo.filter((n) => n !== name);
}

/** Human-readable combo such as `ctrl + shift + esc`. */
export function formatCombo(combo: readonly string[]): string {
  return combo.join(" + ");
}

/** A combo is complete when it has a non-modifier key (modifiers alone do nothing useful). */
export function hasMainKey(combo: readonly string[]): boolean {
  return combo.some((n) => !isModifier(n));
}
