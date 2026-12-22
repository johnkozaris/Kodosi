import { useScript as usePasskeys } from "keycloakify/login/pages/Login.useScript";
import { FingerprintPattern } from "lucide-react";
import { useState } from "react";

import { BrandMark } from "../../parts/brands";
import { buttonClass } from "../../parts/button";
import { CodeTiles } from "../../parts/code";
import { Go, PasswordRow, SwitchRow, TextRow } from "../../parts/rows";
import { Note, QuietLink, Way } from "../../parts/text";
import { heldCode, showsCodes } from "../device";
import { i18n, isMessage, nameLabel, say } from "../i18n";
import type { Page } from "../KcContext";
import { Stage } from "../stage";
import { keepWay, lastWay } from "../ways";
import { PASSKEY_BUTTON, PasskeyForms } from "./passkey";

const PASSKEY_PROBLEMS = [
  "webauthn-error-api-get",
  "webauthn-error-auth-verification",
  "webauthn-error-different-user",
  "webauthn-error-user-not-found",
] as const;

export function SignIn(kcContext: Page<"login.ftl" | "login-username.ftl" | "login-password.ftl">) {
  const { url, client, message, messagesPerField } = kcContext;
  const named = kcContext.pageId === "login-password.ftl" ? undefined : kcContext;
  const secret = kcContext.pageId === "login-username.ftl" ? undefined : kcContext;
  const asksName = named && !named.usernameHidden;
  const passkey = kcContext.enableWebAuthnConditionalUI === true;
  usePasskeys({ webAuthnButtonId: PASSKEY_BUTTON, kcContext, i18n });

  const problem = messagesPerField.getFirstError("username", "password");
  const note =
    passkey &&
    message?.type === "error" &&
    PASSKEY_PROBLEMS.some((key) => isMessage(message.summary, key))
      ? message.summary
      : undefined;
  const code = showsCodes(client) && heldCode();
  const [last] = useState(lastWay);
  const providers = (named?.social?.providers ?? []).toSorted(
    (a, b) => Number(b.alias === last) - Number(a.alias === last),
  );
  return (
    <Stage
      title={say("kdsSignIn")}
      lead={code && <CodeTiles small code={code} label={say("kdsCodeFromApp")} />}
      problem={problem}
      quiet={!!note}
      below={
        <>
          {secret?.realm.resetPasswordAllowed && (
            <QuietLink href={secret.url.loginResetCredentialsUrl}>{say("kdsForgot")}</QuietLink>
          )}
          {(passkey || providers.length > 0) && (
            <div className="mt-2 flex w-full flex-col gap-2">
              {passkey && (
                <Way
                  id={PASSKEY_BUTTON}
                  icon={<FingerprintPattern />}
                  onClick={() => keepWay(null)}
                  aria-describedby={note && "passkey-note"}
                >
                  {say("kdsPasskeySignIn")}
                </Way>
              )}
              <div aria-live="polite">{note && <Note text={note} id="passkey-note" />}</div>
              {providers.length > 0 && (
                <div className="grid grid-cols-[repeat(auto-fit,minmax(104px,1fr))] gap-2">
                  {providers.map((provider) => (
                    <Way
                      key={provider.alias}
                      id={`social-${provider.alias}`}
                      href={provider.loginUrl}
                      aria-label={say("kdsContinueWith", provider.displayName)}
                      icon={<BrandMark {...provider} />}
                      mark={provider.alias === last ? say("kdsLastUsed") : undefined}
                      onClick={() => keepWay(provider.alias)}
                    >
                      {provider.displayName}
                    </Way>
                  ))}
                </div>
              )}
            </div>
          )}
          {named?.realm.password &&
            named.realm.registrationAllowed &&
            !named.registrationDisabled && (
              <p className="mt-3 text-footnote text-ink-muted">
                {say("kdsNewHere")}{" "}
                <QuietLink href={named.url.registrationUrl}>{say("kdsMakeAccount")}</QuietLink>
              </p>
            )}
        </>
      }
    >
      {(!named || named.realm.password) && (
        <form
          id="kc-form-login"
          action={url.loginAction}
          method="post"
          noValidate
          onSubmit={() => keepWay(null)}
        >
          {asksName && (
            <TextRow
              id="username"
              name="username"
              label={nameLabel(named.realm)}
              defaultValue={named.login.username ?? ""}
              autoFocus={!secret || !named.login.username}
              autoComplete={passkey ? "username webauthn" : "username"}
              autoCapitalize="none"
              spellCheck={false}
              required
              invalid={!!problem}
              end={!secret && <Go label={say("kdsContinue")} name="login" id="kc-login" />}
            />
          )}
          {secret && (
            <PasswordRow
              id="password"
              name="password"
              label={say("kdsPassword")}
              autoComplete="current-password"
              autoFocus={!asksName || !!named.login.username}
              required
              invalid={!!problem}
              end={<Go label={say("kdsSignIn")} name="login" id="kc-login" />}
            />
          )}
          {!asksName && !secret && (
            <div className="p-3">
              <button
                type="submit"
                name="login"
                id="kc-login"
                className={buttonClass({ variant: "primary", size: "lg", className: "w-full" })}
              >
                {say("kdsContinue")}
              </button>
            </div>
          )}
          {asksName && named.realm.rememberMe && (
            <SwitchRow
              id="rememberMe"
              name="rememberMe"
              label={say("kdsKeepSignedIn")}
              defaultChecked={!!named.login.rememberMe}
            />
          )}
          {kcContext.pageId === "login.ftl" && (
            <input
              type="hidden"
              id="id-hidden-input"
              name="credentialId"
              value={kcContext.auth.selectedCredential}
            />
          )}
        </form>
      )}
      {passkey && <PasskeyForms url={url} authenticators={kcContext.authenticators} />}
    </Stage>
  );
}
