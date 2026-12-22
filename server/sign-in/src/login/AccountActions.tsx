import { lazy } from "react";

import type { KcContext } from "./KcContext";
import { CheckPage } from "./pages/check";
import { LinkAccount, ReplaceLink, Ways } from "./pages/choices";
import { ConfigTotp, Otp, RecoveryConfig, RecoveryInput } from "./pages/codes";
import { NewEmail, Register, ReviewProfile, Welcome } from "./pages/join";
import { Email, MailCode } from "./pages/mail";
import { DeleteAccount, Expired, Failure, Info, RemoveWay, SignOut } from "./pages/notices";
import { ResetPassword, UpdatePassword } from "./pages/password";
import { Terms } from "./pages/terms";

const Other = lazy(() => import("./pages/other"));

export default function AccountActions({ kcContext }: { kcContext: KcContext }) {
  switch (kcContext.pageId) {
    case "register.ftl":
      return <Register kcContext={kcContext} />;
    case "login-update-profile.ftl":
      return <Welcome kcContext={kcContext} />;
    case "idp-review-user-profile.ftl":
      return <ReviewProfile kcContext={kcContext} />;
    case "update-email.ftl":
      return <NewEmail kcContext={kcContext} />;
    case "login-reset-password.ftl":
      return <ResetPassword kcContext={kcContext} />;
    case "login-update-password.ftl":
      return <UpdatePassword kcContext={kcContext} />;
    case "kodosi-email.ftl":
      return <Email kcContext={kcContext} />;
    case "kodosi-code.ftl":
      return <MailCode kcContext={kcContext} />;
    case "login-otp.ftl":
      return <Otp kcContext={kcContext} />;
    case "login-config-totp.ftl":
      return <ConfigTotp kcContext={kcContext} />;
    case "login-recovery-authn-code-input.ftl":
      return <RecoveryInput kcContext={kcContext} />;
    case "login-recovery-authn-code-config.ftl":
      return <RecoveryConfig kcContext={kcContext} />;
    case "select-authenticator.ftl":
      return <Ways kcContext={kcContext} />;
    case "login-idp-link-confirm.ftl":
      return <LinkAccount kcContext={kcContext} />;
    case "login-idp-link-confirm-override.ftl":
      return <ReplaceLink kcContext={kcContext} />;
    case "info.ftl":
      return <Info kcContext={kcContext} />;
    case "error.ftl":
      return <Failure kcContext={kcContext} />;
    case "login-page-expired.ftl":
      return <Expired kcContext={kcContext} />;
    case "logout-confirm.ftl":
      return <SignOut kcContext={kcContext} />;
    case "delete-credential.ftl":
      return <RemoveWay kcContext={kcContext} />;
    case "delete-account-confirm.ftl":
      return <DeleteAccount kcContext={kcContext} />;
    case "turnstile-form.ftl":
    case "turnstile-registration-form.ftl":
      return <CheckPage kcContext={kcContext} />;
    case "terms.ftl":
      return <Terms kcContext={kcContext} />;
    default:
      return <Other kcContext={kcContext} />;
  }
}
