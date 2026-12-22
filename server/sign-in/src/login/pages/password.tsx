import type { PasswordPolicies } from "keycloakify/login/KcContext";
import { useState } from "react";

import { Go, SignOutOthers, TextRow } from "../../parts/rows";
import { CancelAction, QuietLink } from "../../parts/text";
import { PersonCheckRow, usePersonCheck } from "../captcha";
import { nameLabel, say } from "../i18n";
import type { Page } from "../KcContext";
import { NewPassword } from "../new-password";
import { Stage } from "../stage";

export function ResetPassword(kcContext: Page<"login-reset-password.ftl">) {
  const { url, realm, auth, messagesPerField } = kcContext;
  const form = "kc-reset-password-form";
  const problem = messagesPerField.getFirstError("username");
  const check = usePersonCheck(kcContext, form);
  return (
    <Stage
      title={say("kdsForgot")}
      lead={say("kdsForgotLead")}
      problem={problem}
      check={check}
      below={<QuietLink href={url.loginUrl}>{say("kdsBackToSignIn")}</QuietLink>}
    >
      <form id={form} action={url.loginAction} method="post" noValidate onSubmit={check.hold}>
        <TextRow
          id="username"
          name="username"
          label={nameLabel(realm)}
          defaultValue={auth?.attemptedUsername ?? ""}
          autoFocus
          autoComplete="username"
          autoCapitalize="none"
          spellCheck={false}
          required
          invalid={!!problem}
          end={<Go label={say("kdsSendCode")} />}
        />
        <PersonCheckRow check={check} />
      </form>
    </Stage>
  );
}

export function UpdatePassword({
  url,
  auth,
  messagesPerField,
  isAppInitiatedAction,
  ...more
}: Page<"login-update-password.ftl">) {
  const { passwordPolicies, username } = more as {
    passwordPolicies?: PasswordPolicies;
    username?: string;
  };
  const [password, setPassword] = useState("");
  const form = "kc-passwd-update-form";
  const problem = messagesPerField.getFirstError("password", "password-confirm");
  return (
    <Stage
      title={say("requiredAction.UPDATE_PASSWORD")}
      problem={problem}
      below={isAppInitiatedAction && <CancelAction form={form} />}
    >
      <form id={form} action={url.loginAction} method="post" noValidate>
        <NewPassword
          name="password-new"
          label={say("kdsNewPassword")}
          value={password}
          onChange={setPassword}
          policies={passwordPolicies}
          person={{ username: username ?? auth?.attemptedUsername }}
          invalid={!!problem}
          autoFocus
          end={<Go label={say("kdsSave")} />}
        />
        <SignOutOthers shown={isAppInitiatedAction} />
      </form>
    </Stage>
  );
}
