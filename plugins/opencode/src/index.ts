/**
 * The server part, which does nothing: dictation runs in the terminal, in
 * `./tui`. It exists so the package also loads from `opencode.json`, where
 * `opencode plugin add` puts it; the terminal loads `./tui` of every plugin
 * the server lists.
 */
import { Plugin } from "@opencode/plugin"
import { PLUGIN_ID } from "./id"

export default Plugin.define({
  id: PLUGIN_ID,
  setup() {},
})
