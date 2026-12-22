import { lazy } from "react";

import { Opening } from "../frame/opening";
import { say, speak } from "./i18n";
import type { KcContext } from "./KcContext";
import { DeviceCode, Grant } from "./pages/device";
import { NewPasskey, Passkey, PasskeyFailed } from "./pages/passkey";
import { Login, LoginPassword, LoginUsername, PasskeyAtName } from "./pages/sign-in";

const AccountActions = lazy(() => import("./AccountActions"));

export default function KcPage({ kcContext }: { kcContext: KcContext }) {
  speak(kcContext);
  return (
    <Opening
      problem={say("kdsErrorTitle")}
      action={say("kdsBackToSignIn")}
      href={kcContext.url.loginRestartFlowUrl || kcContext.url.loginUrl}
    >
      <Route kcContext={kcContext} />
    </Opening>
  );
}

function Route({ kcContext }: { kcContext: KcContext }) {
  switch (kcContext.pageId) {
    case "login.ftl":
      return <Login kcContext={kcContext} />;
    case "login-username.ftl":
      return <LoginUsername kcContext={kcContext} />;
    case "login-password.ftl":
      return <LoginPassword kcContext={kcContext} />;
    case "login-oauth2-device-verify-user-code.ftl":
      return <DeviceCode kcContext={kcContext} />;
    case "login-oauth-grant.ftl":
      return <Grant kcContext={kcContext} />;
    case "webauthn-authenticate.ftl":
      return <Passkey kcContext={kcContext} />;
    case "login-passkeys-conditional-authenticate.ftl":
      return <PasskeyAtName kcContext={kcContext} />;
    case "webauthn-register.ftl":
      return <NewPasskey kcContext={kcContext} />;
    case "webauthn-error.ftl":
      return <PasskeyFailed kcContext={kcContext} />;
    default:
      return <AccountActions kcContext={kcContext} />;
  }
}
