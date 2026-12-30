/**
 * Dictation into the Claude Code prompt, transcribed on this machine by
 * `media-dictate`. Nothing is sent: the text lands in the draft and the user
 * presses Enter.
 *
 * Holding Space records, or tapping it, or the function key the user chooses;
 * `/dictate` starts too. The words go to the prompt as they are said, dimmed
 * until the final text takes their place.
 */
import type { On, PluginOptions } from "claude-code"
import { onCommand } from "./command.ts"
import {
  configure,
  farewell,
  hint,
  isDictating,
  onCleared,
  onEdit,
  onEnter,
  onEscape,
  onTalkKey,
  onUndo,
  onWholeDraft,
  setShell,
  status,
  welcome,
} from "./dictation.ts"
import { onOtherDraft } from "./prompt.ts"

/** This plugin, as Claude Code calls it. */
const NAME = "media-dictate"
/** Why a prompt that got past Enter goes back to the box. */
const NOT_YET = "you are still dictating"

export function register(on: On, options: PluginOptions): void {
  const key = configure(options)

  on("session.start", async ($, e, next) => {
    const started = await next(e)
    if (e.isInteractive && e.surface === "terminal") {
      await $.command.register({
        name: "dictate",
        description: "Dictate into the prompt, or change how: the key, the model or the languages",
        argumentHint: "[hold | tap | off | model | languages]",
        // It has to work while Claude does.
        immediate: true,
        isTerminalOnly: true,
      })
      await welcome($)
    }
    return started
  })
  on("session.end", ($, e, next) => {
    // After these the program goes on, with another conversation.
    if (e.reason !== "clear" && e.reason !== "resume") farewell($)
    return next(e)
  })
  on("command.run", { command: "dictate" }, ($, e) => onCommand($, e.args))

  on("ui.key", { component: "Prompt", key }, ($, e, next) => onTalkKey($, e, next))
  on("ui.key", { component: "Prompt", key: "return" }, ($, e, next) =>
    e.shift || e.meta || e.ctrl ? next(e) : onEnter($, e, next),
  )
  on("ui.key", { component: "Prompt", action: "chat:submit" }, ($, e, next) => onEnter($, e, next))
  on("ui.key", { component: "Prompt", action: "chat:stash" }, (_, e, next) => onWholeDraft(e, next))
  on("ui.key", { component: "Prompt", key: "escape" }, ($, e, next) => onEscape($, e, next))
  on("ui.key", { component: "Prompt", action: "chat:undo" }, ($, e, next) => onUndo($, e, next))

  on("prompt.edit", ($, e, next) => onEdit($, e, next))
  on("prompt.change", ($, e, next) => {
    const { origin } = e
    // Before the draft that there was is forgotten.
    if (origin.kind === "clear") onCleared($).catch(() => {})
    // What it writes itself it knows already, and is told of at any time.
    if (origin.kind !== "plugin" || origin.name !== NAME) onOtherDraft(e)
    return next(e)
  })
  // Enter that was read together with other keys, which no `ui.key` tells.
  on("prompt.submit", { origin: { kind: "composer" } }, ($, e, next) => (isDictating() ? { drop: NOT_YET } : next(e))).catch(
    ($, e, next) => (isDictating() && !next.called ? { drop: NOT_YET } : next(e)),
  )

  on("ui.render", { component: "PromptHint" }, async ($, e, next) => {
    setShell(e.props.isShellMode === true)
    const now = status()
    if (now) {
      const { Box, Text } = $.ui.resolve(e)
      const mark = Text({ color: "error", children: [now.mark] })
      return Box({ flexDirection: "row", children: [mark, Text({ wrap: "truncate-end", children: [now.text] })] })
    }
    const tail = hint()
    return next(tail === undefined ? e : { ...e, props: { ...e.props, tail } })
  })
}
