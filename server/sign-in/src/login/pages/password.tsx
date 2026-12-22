import type { PasswordPolicies } from "keycloakify/login/KcContext";
import { useRef, useState } from "react";

import { Go, PasswordRow, SignOutOthers, TextRow } from "../../parts/rows";
import { QuietLink, quietLink } from "../../parts/text";
import { PersonCheckRow, usePersonCheck } from "../captcha";
import { nameLabel, say } from "../i18n";
import { Stage } from "../stage";
import { meetsPolicy, PolicyTags } from "./policy";
import type { Page } from "./props";

export function ResetPassword({ kcContext }: Page<"login-reset-password.ftl">) {
  const { url, realm, auth, messagesPerField } = kcContext;
  const wrong = messagesPerField.existsError("username");
  const form = "kc-reset-password-form";
  const check = usePersonCheck(kcContext, form);
  return (
    <Stage
      kcContext={kcContext}
      title={say("kdsForgotTitle")}
      lead={say("kdsForgotLead")}
      wrong={wrong || (check.refused && !check.retried)}
      problem={wrong ? messagesPerField.get("username") : undefined}
      quiet={wrong || check.refused}
      waits={check.held}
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
          aria-invalid={wrong}
          end={<Go label={say("kdsSendCode")} />}
        />
        <PersonCheckRow check={check} />
      </form>
    </Stage>
  );
}

export function UpdatePassword({ kcContext }: Page<"login-update-password.ftl">) {
  const { url, messagesPerField, isAppInitiatedAction } = kcContext;
  const [password, setPassword] = useState("");
  const again = useRef<HTMLInputElement>(null);
  const wrong = messagesPerField.existsError("password", "password-confirm");
  const form = "kc-passwd-update-form";
  const { passwordPolicies, username } = kcContext as {
    passwordPolicies?: PasswordPolicies;
    username?: string;
  };
  const person = { username: username ?? kcContext.auth?.attemptedUsername };
  return (
    <Stage
      kcContext={kcContext}
      title={say("kdsPasswordTitle")}
      wrong={wrong}
      problem={wrong ? messagesPerField.getFirstError("password", "password-confirm") : undefined}
      quiet={wrong || kcContext.message?.type === "warning"}
      below={
        isAppInitiatedAction && (
          <button type="submit" form={form} name="cancel-aia" value="true" className={quietLink}>
            {say("kdsCancel")}
          </button>
        )
      }
    >
      <form
        id={form}
        action={url.loginAction}
        method="post"
        noValidate
        onSubmit={(event) => {
          const typed = event.currentTarget.elements.namedItem("password-new");
          if (again.current && typed instanceof HTMLInputElement) again.current.value = typed.value;
        }}
      >
        <PasswordRow
          id="password-new"
          name="password-new"
          label={say("kdsNewPassword")}
          autoComplete="new-password"
          autoFocus
          required
          aria-invalid={wrong}
          onChange={(event) => setPassword(event.target.value)}
          fits={meetsPolicy(passwordPolicies, password, person)}
          show={say("kdsShowPassword")}
          hide={say("kdsHidePassword")}
          capsLock={say("kdsCapsLock")}
          end={<Go label={say("kdsSavePassword")} />}
        />
        <input ref={again} type="hidden" id="password-confirm" name="password-confirm" />
        <PolicyTags policies={passwordPolicies} password={password} username={person.username} />
        <SignOutOthers shown={!!isAppInitiatedAction} label={say("kdsSignOutOthers")} />
      </form>
    </Stage>
  );
}
