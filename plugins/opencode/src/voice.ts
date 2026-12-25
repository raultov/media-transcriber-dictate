/**
 * Space as the dictation key: held down to talk, or tapped to start and stop.
 *
 * A terminal does not tell that a key was released, and OpenCode does not ask
 * for it from those that could. What a held key does send is the system's key
 * repeat: after a first delay, the same key again every 30 to 90 ms, faster
 * than anyone taps it. So the repeats tell a hold, and their absence its end.
 */

/** How Space dictates: while held, with a tap, or not at all. */
export type VoiceMode = "hold" | "tap" | "off"

export const isVoiceMode = (value: string): value is VoiceMode =>
  value === "hold" || value === "tap" || value === "off"

/** The longest gap between repeats: 30 ms by default on Linux and Windows, 90 on macOS. */
const REPEAT_MS = 120
/** The longest wait between a press and its first repeat: 500 ms by default. */
const FIRST_REPEAT_MS = 1_000
/** How long the repeats have to go on. Pasted spaces come all at once. */
const HOLD_MS = 50
/** Without a repeat for this long, the key is no longer held. */
const RELEASE_MS = 250
/**
 * How long the first repeat of a tap may take. A second tap sooner than this
 * is taken for it: nobody dictates in that time.
 */
const TAP_MS = 700

/** What a Space from the terminal is. */
export type Press =
  /** A space like any other, as far as can be told yet. */
  | "space"
  /** One more repeat of a key that is being held. */
  | "hold"
  /** A repeat of a press that was already taken: never a space. */
  | "repeat"

/** Tells what each Space is from when it arrives. Times are in milliseconds. */
export class SpaceKey {
  private last = Number.NEGATIVE_INFINITY
  /** While a press is taken: how long its next repeat may take. */
  private grace: number | undefined
  private repeats = 0
  /** When the first of the repeats arrived. */
  private since = 0
  /** Spaces from this key press, the last one included. */
  private count = 0

  /** Spaces this hold typed before the one that told it. */
  get typed(): number {
    return this.count - 1
  }

  press(now: number): Press {
    const gap = now - this.last
    const taken = this.grace !== undefined
    this.last = now
    if (this.grace !== undefined && gap <= this.grace) {
      this.grace = RELEASE_MS
      return "repeat"
    }
    this.grace = undefined
    if (gap > REPEAT_MS) {
      // A new press, or the first repeat of the one before, which typed a
      // space too unless it was taken.
      this.count = !taken && gap <= FIRST_REPEAT_MS ? 2 : 1
      this.repeats = 0
      return "space"
    }
    this.repeats += 1
    this.count += 1
    if (this.repeats === 1) this.since = now - gap
    return this.repeats >= 2 && now - this.since >= HOLD_MS ? "hold" : "space"
  }

  /**
   * The hold just seen dictates: until the key is released it types nothing.
   * One that is not taken goes on typing, and is still a hold at its next
   * repeat.
   */
  takeHold(): void {
    this.grace = RELEASE_MS
  }

  /** The tap just seen starts or stops a dictation: if it lasts, its repeats type nothing. */
  takeTap(): void {
    this.grace = TAP_MS
  }

  /** Another key was pressed: the next Space starts anew. */
  interrupt(): void {
    if (this.grace === undefined) this.last = Number.NEGATIVE_INFINITY
  }

  released(now: number): boolean {
    return now - this.last > RELEASE_MS
  }
}
