/** Which key dictates, as the user names it in the options of the plugin. */

const FUNCTION_KEY = /^(?:(?:ctrl|alt|shift|super)\+)*f(?:[1-9]|1\d|2[0-4])$/

/**
 * The dictation key the user asked for, as OpenCode binds it: `space`, or a
 * function key with or without modifiers. Undefined for any other. One that
 * types would do so while it is held, and so would a letter with Ctrl when
 * Ctrl is released first.
 */
export function dictationKey(asked: string): string | undefined {
  const key = asked.trim().toLowerCase()
  return key === "space" || FUNCTION_KEY.test(key) ? key : undefined
}

/** The key as the user reads it: `ctrl+f8` is «Ctrl+F8». */
export function keyName(key: string): string {
  if (key === "space") return "Space"
  return key
    .split("+")
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join("+")
}
