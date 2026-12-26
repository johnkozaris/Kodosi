const TAP_MILLIS = 400;
const TAP_STRAY = 12;
/** How fast the page goes when the fingers leave it is how far it went in this time before. */
const THROW_MILLIS = 80;
/** A page that somebody threw comes to rest as the pages of the system do. */
const GLIDE_MILLIS = 325;
const STILL = 0.02;

interface Hooks {
  /** Whether one finger draws, so that it takes two to move the page. */
  draws(): boolean;
  /** Another finger came, so the first one does not mean to draw. */
  joined(): void;
  tapped(fingers: number): void;
}

/** What several fingers do on the page together: they tap, and where one finger draws, two move it. */
export function watchFingers(page: HTMLElement, hooks: Hooks): void {
  const down = new Map<number, { readonly x: number; readonly y: number; now: number }>();
  let most = 0;
  let since = 0;
  let spoiled = false;
  let pulls = false;
  /** The place on the page between the fingers. */
  let held = 0;
  let trail: { readonly when: number; readonly top: number }[] = [];
  let gliding = 0;

  const middle = () => [...down.values()].reduce((sum, { now }) => sum + now, 0) / down.size;
  const hold = () => {
    held = page.scrollTop + middle();
  };
  const glide = (top: number, speed: number, before: number) => {
    if (Math.abs(speed) < STILL || document.documentElement.dataset.motion === "reduce") return;
    gliding = requestAnimationFrame((now) => {
      const passed = Math.max(0, now - before);
      page.scrollTop = top + speed * passed;
      glide(top + speed * passed, speed * Math.exp(-passed / GLIDE_MILLIS), now);
    });
  };

  const press = (event: PointerEvent) => {
    cancelAnimationFrame(gliding);
    if (event.pointerType !== "touch") return;
    const { clientX: x, clientY: y, target, timeStamp } = event;
    if (!down.size) [most, since, spoiled] = [0, timeStamp, false];
    down.set(event.pointerId, { x, y, now: y });
    most = Math.max(most, down.size);
    if (down.size < 2 || !hooks.draws() || !page.contains(target as Node)) return;
    event.stopImmediatePropagation();
    if (!pulls) hooks.joined();
    [pulls, trail] = [true, []];
    hold();
  };

  const move = ({ pointerId, clientX, clientY, timeStamp }: PointerEvent) => {
    const finger = down.get(pointerId);
    if (!finger) return;
    if (Math.hypot(clientX - finger.x, clientY - finger.y) > TAP_STRAY) spoiled = true;
    finger.now = clientY;
    if (!pulls) return;
    trail.push({ when: timeStamp, top: page.scrollTop });
    page.scrollTop = held - middle();
  };

  const lift = ({ pointerId, type, timeStamp }: PointerEvent) => {
    if (!down.delete(pointerId)) return;
    if (type !== "pointerup") spoiled = true;
    if (pulls && down.size > 1) hold();
    else if (pulls) {
      pulls = false;
      const start = trail.find(({ when }) => timeStamp - when < THROW_MILLIS);
      const { scrollTop } = page;
      if (start)
        glide(scrollTop, (scrollTop - start.top) / Math.max(1, timeStamp - start.when), timeStamp);
    }
    if (down.size || spoiled || most < 2 || timeStamp - since > TAP_MILLIS) return;
    hooks.tapped(most);
  };

  document.addEventListener("pointerdown", press, true);
  document.addEventListener("pointermove", move, { capture: true, passive: true });
  document.addEventListener("pointerup", lift, true);
  document.addEventListener("pointercancel", lift, true);
}
