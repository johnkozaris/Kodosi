import { type ComponentType, lazy } from "react";

import type { KcContext, Pages } from "./KcContext";
import { CheckPage } from "./pages/check";
import { LinkAccount, ReplaceLink, Ways } from "./pages/choices";
import { ConfigTotp, Otp, RecoveryConfig, RecoveryInput } from "./pages/codes";
import { Joining } from "./pages/join";
import { Email, MailCode } from "./pages/mail";
import { DeleteAccount, Expired, Failure, Info, RemoveWay, SignOut } from "./pages/notices";
import { ResetPassword, UpdatePassword } from "./pages/password";
import { Terms } from "./pages/terms";

const pages: Pages = {
  "register.ftl": Joining,
  "login-update-profile.ftl": Joining,
  "idp-review-user-profile.ftl": Joining,
  "update-email.ftl": Joining,
  "login-reset-password.ftl": ResetPassword,
  "login-update-password.ftl": UpdatePassword,
  "kodosi-email.ftl": Email,
  "kodosi-code.ftl": MailCode,
  "login-otp.ftl": Otp,
  "login-config-totp.ftl": ConfigTotp,
  "login-recovery-authn-code-input.ftl": RecoveryInput,
  "login-recovery-authn-code-config.ftl": RecoveryConfig,
  "select-authenticator.ftl": Ways,
  "login-idp-link-confirm.ftl": LinkAccount,
  "login-idp-link-confirm-override.ftl": ReplaceLink,
  "info.ftl": Info,
  "error.ftl": Failure,
  "login-page-expired.ftl": Expired,
  "logout-confirm.ftl": SignOut,
  "delete-credential.ftl": RemoveWay,
  "delete-account-confirm.ftl": DeleteAccount,
  "turnstile-form.ftl": CheckPage,
  "turnstile-registration-form.ftl": CheckPage,
  "terms.ftl": Terms,
};
// Keycloak has more pages than a Kodosi realm shows. They keep Keycloakify's content in our frame.
const Other = lazy(() => import("./pages/other"));

export default function MorePages(kcContext: KcContext) {
  const Shown = (pages[kcContext.pageId] ?? Other) as ComponentType<KcContext>;
  return <Shown {...kcContext} />;
}
