import { lazy } from "react";

import { Opening } from "../frame/opening";
import type { KcContext } from "./KcContext";
import type { Account } from "./keycloak";
import { loadWords, say } from "./words";

/** The account page with the words of its language. It signs in once, however often React draws. */
export function startAccount(kcContext: KcContext, sample?: Account) {
  const Shown = lazy(async () => {
    const [{ default: KcPage }, { openAccount }] = await Promise.all([
      import("./KcPage"),
      import("./keycloak"),
      loadWords(kcContext),
    ]);
    const account = sample ?? openAccount(kcContext);
    return { default: () => <KcPage kcContext={kcContext} account={account} /> };
  });
  return (
    <Opening recovery={() => ({ problem: say("unreachable"), action: say("kdsTryAgain") })}>
      <Shown />
    </Opening>
  );
}
