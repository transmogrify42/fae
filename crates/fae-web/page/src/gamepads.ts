// The gamepads of this computer, for games in the desktop.

import type { Pad, Shake } from "./between.ts";

/** How often to look at them, in milliseconds. Browsers have no event for what is pressed. */
const LOOK = 4;

/** Twice as many as any standard one has. A bit has to be left for each. */
const BUTTONS = 31;

const TRIGGERS = [6, 7] as const;

/** The part of the browser's `Gamepad` that this needs. */
type Seen = Pick<Gamepad, "axes"> & { buttons: readonly Pick<GamepadButton, "pressed" | "value">[] };

type State = Omit<Pad, "does" | "number">;

export function read({ axes, buttons }: Seen): State {
  // The two directions aren't equally long.
  const axis = (at: number): number => Math.round(Math.min(1, Math.max(-1, axes[at] ?? 0)) * 0x7fff);
  const trigger = (at: number): number => Math.round((buttons[at]?.value ?? 0) * 0xff);
  const pressed = buttons
    .slice(0, BUTTONS)
    .reduce((all, button, at) => all | (button.pressed ? 1 << at : 0), 0);
  return {
    isThere: true,
    buttons: pressed,
    axes: [axis(0), axis(1), axis(2), axis(3)],
    triggers: [trigger(TRIGGERS[0]), trigger(TRIGGERS[1])],
  };
}

const NOTHING: State = { isThere: true, buttons: 0, axes: [0, 0, 0, 0], triggers: [0, 0] };
const GONE: State = { ...NOTHING, isThere: false };

/** Whether nothing on it is pressed. */
function isStill(state: State): boolean {
  return isSame(state, NOTHING);
}

function isSame(one: State, other: State): boolean {
  return JSON.stringify(one) === JSON.stringify(other);
}

export class Gamepads {
  #tell: (pad: Pad) => void;
  /** Whether they are for the desktop now. */
  #isPlaying: () => boolean;
  /** What the desktop knows. */
  #sent = new Map<number, State>();
  #timer: number | undefined;

  constructor(tell: (pad: Pad) => void, isPlaying: () => boolean) {
    this.#tell = tell;
    this.#isPlaying = isPlaying;
    for (const name of ["gamepadconnected", "gamepaddisconnected"]) {
      addEventListener(name, () => this.#watch());
    }
  }

  /** A new connection knows nothing. */
  startOver(): void {
    this.#sent.clear();
  }

  /** Says again what is held. */
  confirm(): void {
    for (const [number, state] of this.#sent) {
      if (!isStill(state)) {
        this.#tell({ does: "play", number, ...state });
      }
    }
  }

  shake({ number, slow, fast, millis }: Shake): void {
    const motor = this.#all().get(number)?.vibrationActuator;
    // Not all browsers have it, and some gamepads refuse.
    const done = motor?.playEffect("dual-rumble", {
      // The most that browsers allow.
      duration: Math.min(millis, 5000),
      strongMagnitude: slow / 0xffff,
      weakMagnitude: fast / 0xffff,
    });
    done?.catch(() => {});
  }

  #all(): Map<number, Gamepad> {
    const all = navigator.getGamepads().filter((pad) => pad !== null);
    return new Map(all.filter((pad) => pad.connected).map((pad) => [pad.index, pad]));
  }

  #watch(): void {
    if (this.#all().size > 0) {
      this.#timer ??= setInterval(() => this.#look(), LOOK);
    } else {
      clearInterval(this.#timer);
      this.#timer = undefined;
    }
    this.#look();
  }

  #look(): void {
    const all = this.#all();
    const isPlaying = this.#isPlaying();
    for (const [number, pad] of all) {
      const old = this.#sent.get(number);
      if (!isPlaying && !old) {
        continue;
      }
      const state = isPlaying ? read(pad) : NOTHING;
      if (!old || !isSame(old, state)) {
        this.#sent.set(number, state);
        this.#tell({ does: "play", number, ...state });
      }
    }
    for (const number of this.#sent.keys()) {
      if (!all.has(number)) {
        this.#sent.delete(number);
        this.#tell({ does: "play", number, ...GONE });
      }
    }
  }
}
