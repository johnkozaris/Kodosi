import { lazy } from "react";

import { Opening } from "../frame/opening";
import type { KcContext } from "./KcContext";
import type { openAccount } from "./keycloak";
import { loadWords, say } from "./words";

/** The account page. It comes together with the words of its language. */
export function startAccount(kcContext: KcContext, open?: typeof openAccount) {
  const Account = lazy(async () => {
    const [page] = await Promise.all([import("./KcPage"), loadWords(kcContext)]);
    return page;
  });
  return (
    <Opening recovery={() => ({ problem: say("unreachable"), action: say("kdsTryAgain") })}>
      <Account kcContext={kcContext} {...(open && { open })} />
    </Opening>
  );
}
