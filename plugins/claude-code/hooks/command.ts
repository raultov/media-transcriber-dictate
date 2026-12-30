/** `/dictate`: alone it dictates, and with a word after it changes how. */
import type { CommandRunResult, EngineInterface } from "claude-code"
import {
  FROM_SETTINGS,
  binary,
  chosenModel,
  farewell,
  isDictating,
  setNotice,
  talkKey,
  tell,
  toggle,
  whyNot,
} from "./dictation.ts"
import { downloadModel, languages, listModels } from "./program.ts"
import { type VoiceMode, isVoiceMode } from "./shared/key.ts"
import { type Languages, namesOf, separate } from "./shared/languages.ts"
import { type Model, type Models, findModel, sizeLabel, traits } from "./shared/models.ts"
import { messageOf } from "./shared/text.ts"

const DOWNLOAD = "Download it"
const ONLY_ENGLISH = "Only English"
const ANY = "Any language, with more mistakes"
/** How many answers a question of Claude Code's takes, besides one typed by the user. */
const MOST_ANSWERS = 4
/** How often to look whether the dictation is over. */
const WAIT_MS = 300

/** The model being downloaded. */
let downloading: string | undefined

/** What `/dictate` with `args` answers in the conversation, which the model does not read. */
export async function onCommand($: EngineInterface, args: string): Promise<CommandRunResult> {
  const asked = args.trim().toLowerCase()
  if (asked === "") {
    toggle($, "command")
    return {}
  }
  const text = await change($, asked).catch((error: unknown) => whyNot(messageOf(error)))
  return text === undefined ? {} : { text, isTextDisplayOnly: true }
}

/** Changes what is asked, and says how it is now. Undefined if the user leaves it as it was. */
async function change($: EngineInterface, asked: string): Promise<string | undefined> {
  const [first = "", ...rest] = asked.split(/\s+/)
  if (first === "model") return chooseModel($, rest.join(" "))
  if (first === "languages" || first === "language") return chooseLanguages($, rest.join(" "))
  if (!isVoiceMode(asked)) return `/dictate ${asked} does not exist: use hold, tap, off, model or languages`
  await setOption($, "mode", asked)
  return howTo(asked)
}

/** What to do with the dictation key in a mode. */
function howTo(mode: VoiceMode): string {
  const { name, quiet } = talkKey()
  switch (mode) {
    case "hold":
      return `Hold ${name} while you speak, and release it to insert the text`
    case "tap":
      return `Tap ${name} to start${quiet ? "" : ", on an empty prompt,"} and again to stop`
    case "off":
      return `${name} ${quiet ? "does nothing" : "only types"} now; /dictate still dictates`
  }
}

/**
 * Saves an option of the plugin, as `/config` does. Claude Code loads the
 * plugin again with it, so this is the last thing to do.
 */
async function setOption($: EngineInterface, name: "mode" | "model", value: string): Promise<void> {
  // It would end with the plugin.
  if (downloading !== undefined) throw new Error(`Still downloading ${downloading}: wait for it to end`)
  farewell($)
  const { deny } = await $.config.set({ key: `${$.plugin.name}.${name}`, value })
  if (deny !== undefined) throw new Error(`It could not be saved: ${deny}`)
}

/** Asks, and returns undefined if the user leaves. */
async function ask($: EngineInterface, question: string, answers: readonly string[]): Promise<string | undefined> {
  return $.ui.ask(question, { header: "Dictation", options: answers.slice(0, MOST_ANSWERS) }).catch(() => undefined)
}

/** `/dictate model`, with a name, `default`, or nothing to be asked. */
async function chooseModel($: EngineInterface, asked: string): Promise<string | undefined> {
  const models = await listModels($, await binary($))
  const wanted = asked === "" ? await askModel($, models) : asked
  if (wanted === undefined) return undefined
  if (wanted === "default") {
    await setOption($, "model", FROM_SETTINGS)
    return `Dictation model: ${models.inSettings ?? "the one"}, from the settings of media-dictate`
  }
  const model = findModel(models.known, wanted)
  if (!model) return `There is no model ${wanted}: use ${models.known.map(({ name }) => name).join(", ")} or default`
  if (!model.installed) return fetchModel($, model)
  await setOption($, "model", model.name)
  return `Dictation model: ${model.name}`
}

async function askModel($: EngineInterface, { known, inSettings }: Models): Promise<string | undefined> {
  const onGpu = known.some((model) => model.onGpu)
  const now = chosenModel() ?? inSettings
  const label = ({ name, size, installed }: Model) =>
    [name, traits(name, onGpu), !installed && `to download, ${sizeLabel(size)}`, name === now && "in use"]
      .filter(Boolean)
      .join(" · ")
  const answer = await ask($, "Which model do you want to dictate with?", known.map(label))
  return known.find((model) => label(model) === answer)?.name ?? answer?.trim().toLowerCase()
}

/** Asks, and downloads the model, which the user need not wait for. */
async function fetchModel($: EngineInterface, { name, size }: Model): Promise<string | undefined> {
  if (downloading !== undefined) return `Still downloading ${downloading}: wait for it to end`
  const question = `${name} is not on this machine. Download it, ${sizeLabel(size)}, from Hugging Face?`
  if ((await ask($, question, [DOWNLOAD, "Cancel"])) !== DOWNLOAD) return undefined
  downloading = name
  setNotice($, `↓ downloading ${name}…`)
  void download($, name)
  return `Downloading ${name}: you can go on dictating meanwhile, and it is used once it is here`
}

async function download($: EngineInterface, name: string): Promise<void> {
  try {
    await downloadModel($, await binary($), name)
    // One in progress would end with the plugin.
    while (isDictating()) await $.clock.sleep(WAIT_MS)
    downloading = undefined
    // It stays in the conversation. A message would go away with the plugin.
    $.ui.log(`${name} is downloaded: it is the dictation model from now on`)
    await setOption($, "model", name)
  } catch (error) {
    downloading = undefined
    const why = `${name} was not downloaded: ${whyNot(messageOf(error))}`
    $.ui.log(why)
    tell($, why, "long")
  }
  setNotice($, undefined)
}

/** `/dictate languages`, with them, the mother tongue first, with `any`, or with nothing to be asked. */
async function chooseLanguages($: EngineInterface, asked: string): Promise<string | undefined> {
  const program = await binary($)
  const wanted = asked === "" ? await askLanguages($, await languages($, program)) : asked
  if (wanted === undefined) return undefined
  const { chosen, known } = await languages($, program, separate(wanted))
  return `Dictation languages: ${chosen.length > 0 ? namesOf(chosen, known) : "any"}`
}

async function askLanguages($: EngineInterface, { chosen, known }: Languages): Promise<string | undefined> {
  const now = chosen.length > 0 ? `${namesOf(chosen, known)}, as now` : undefined
  const question = "Which languages do you dictate in? Type them, your mother tongue first, such as: spanish english"
  const answer = await ask($, question, [now ?? ONLY_ENGLISH, ANY])
  if (answer === undefined || answer === now) return undefined
  if (answer === ANY) return "any"
  return answer === ONLY_ENGLISH ? "en" : answer
}
