import type { Box } from "./carry";
import { spring } from "./motion";

const SIDES = ["x", "y", "w", "h"] as const;
const STEP = 1 / 120;

/** A box that goes after another one like a spring. */
export class Follower {
  at: Box;
  readonly speed: Box = { x: 0, y: 0, w: 0, h: 0 };

  constructor(at: Box) {
    this.at = at;
  }

  jump(to: Box) {
    this.at = { ...to };
    for (const side of SIDES) this.speed[side] = 0;
  }

  /** Whether it is still on its way after these seconds. */
  follow(to: Box, seconds: number): boolean {
    const { stiffness, damping, mass = 1 } = spring;
    const { at, speed } = this;
    for (let left = seconds; left > 0; left -= STEP) {
      const time = Math.min(left, STEP);
      for (const side of SIDES) {
        speed[side] += ((stiffness * (to[side] - at[side]) - damping * speed[side]) / mass) * time;
        at[side] += speed[side] * time;
      }
    }
    return SIDES.some((side) => Math.abs(to[side] - at[side]) > 0.05 || Math.abs(speed[side]) > 2);
  }
}
