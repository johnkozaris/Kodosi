import { lazy } from "react";

import { Opening } from "../frame/opening";
import type { KcContext } from "./KcContext";
import type { Account } from "./keycloak";
import { loadWords, say } from "./words";

const AGAIN = "kodosi.again";

/** Loads the page again, once. A browser that keeps no such mark does not. */
function reloadsOnce(): boolean {
  try {
    if (sessionStorage.getItem(AGAIN)) return false;
    sessionStorage.setItem(AGAIN, "1");
  } catch {
    return false;
  }
  location.reload();
  return true;
}

function opened() {
  try {
    sessionStorage.removeItem(AGAIN);
  } catch {
    // Without this storage nothing was marked.
  }
}

/** The account page with the words of its language. The account is made once, not by a drawing. */
export function startAccount(kcContext: KcContext, sample?: Account) {
  const Shown = lazy(async () => {
    const parts = Promise.all([import("./KcPage"), import("./keycloak"), loadWords(kcContext)]);
    // A script that did not come is often one of the version before. A new load brings today's, and the person
    // sees nothing of it. Only a second miss shows.
    const [{ default: KcPage }, { openAccount }] = await parts.catch((error: unknown) => {
      if (reloadsOnce()) return new Promise<never>(() => {});
      throw error;
    });
    opened();
    const account = sample ?? openAccount(kcContext);
    return { default: () => <KcPage kcContext={kcContext} account={account} /> };
  });
  return (
    <Opening recovery={() => ({ problem: say("unreachable"), action: say("kdsTryAgain") })}>
      <Shown />
    </Opening>
  );
}
