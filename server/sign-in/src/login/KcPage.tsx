import { type ComponentType, lazy } from "react";

import { Opening } from "../frame/opening";
import { say, speak } from "./i18n";
import type { KcContext, Pages } from "./KcContext";
import { DeviceCode, Grant } from "./pages/device";
import { NewPasskey, Passkey, PasskeyFailed } from "./pages/passkey";
import { SignIn } from "./pages/sign-in";
import { Here } from "./stage";

// These come with the first load. The others follow when they are needed.
const first: Pages = {
  "login.ftl": SignIn,
  "login-username.ftl": SignIn,
  "login-password.ftl": SignIn,
  "login-oauth2-device-verify-user-code.ftl": DeviceCode,
  "login-oauth-grant.ftl": Grant,
  "webauthn-authenticate.ftl": Passkey,
  "webauthn-register.ftl": NewPasskey,
  "webauthn-error.ftl": PasskeyFailed,
};
const MorePages = lazy(() => import("./more-pages"));

export default function KcPage({ kcContext }: { kcContext: KcContext }) {
  speak(kcContext);
  const Shown = (first[kcContext.pageId] ?? MorePages) as ComponentType<KcContext>;
  return (
    <Opening
      recovery={() => ({
        problem: say("kdsErrorTitle"),
        action: say("kdsBackToSignIn"),
        href: kcContext.url.loginRestartFlowUrl || kcContext.url.loginUrl,
      })}
    >
      <Here value={kcContext}>
        <Shown {...kcContext} />
      </Here>
    </Opening>
  );
}
