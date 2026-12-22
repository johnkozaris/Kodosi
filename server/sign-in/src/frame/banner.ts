import { useLayoutEffect } from "react";

import { carry } from "./carry";
import { play, springSoft } from "./motion";

/**
 * The card that index.html drew goes when this page has its own. On a page with a banner it fades,
 * and the wordmark grows out of the logo.
 */
export function useBanner(banner: boolean) {
  useLayoutEffect(() => {
    const drawn = document.getElementById("carry");
    if (!banner) return drawn?.remove();
    const logo = document.getElementById("logo") as HTMLElement;
    const mark = logo.firstElementChild as HTMLElement;
    const was = mark.getBoundingClientRect();
    logo.dataset.banner = "";
    if (carry) {
      const to = mark.getBoundingClientRect();
      const small = `translate(${was.left - to.left}px, ${was.top - to.top}px) scale(${was.width / to.width})`;
      play(
        mark,
        [
          { transformOrigin: "0 0", transform: small },
          { transformOrigin: "0 0", transform: "none" },
        ],
        springSoft,
      );
    }
    if (drawn) {
      const fade = play(drawn, [{ opacity: 1 }, { opacity: 0 }], springSoft, { fill: "forwards" });
      void fade.finished.finally(() => drawn.remove());
    }
    return () => {
      delete logo.dataset.banner;
    };
  }, [banner]);
}
