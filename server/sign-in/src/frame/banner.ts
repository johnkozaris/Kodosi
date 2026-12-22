import { useLayoutEffect } from "react";

import { carried, dropDrawn, fadeDrawn } from "./carry";
import { play, springSoft } from "./motion";

/** On a page with a banner, the wordmark grows out of the logo while the last page's card fades. */
export function useBanner(banner: boolean) {
  useLayoutEffect(() => {
    const logo = document.getElementById("logo");
    const mark = logo?.firstElementChild;
    if (!banner || !logo || !mark) return dropDrawn();
    const was = mark.getBoundingClientRect();
    logo.dataset.banner = "";
    if (carried()) {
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
      fadeDrawn();
    }
    return () => {
      delete logo.dataset.banner;
    };
  }, [banner]);
}
