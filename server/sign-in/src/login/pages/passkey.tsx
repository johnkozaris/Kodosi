import { useScript as usePasskey } from "keycloakify/login/pages/WebauthnAuthenticate.useScript";
import { useScript as useNewPasskey } from "keycloakify/login/pages/WebauthnRegister.useScript";
import { FingerprintPattern, RotateCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import { ActionRow, composingKey, SignOutOthers, TextRow } from "../../parts/rows";
import { quietLink } from "../../parts/text";
import { IconTile } from "../../parts/tile";
import { i18n, say } from "../i18n";
import { Stage } from "../stage";
import type { Page } from "./props";

export const PASSKEY_BUTTON = "authenticateWebAuthnButton";

export function PasskeyForms({ action, known }: { action: string; known?: string[] | undefined }) {
  return (
    <>
      <form id="webauth" action={action} method="post" hidden>
        <input type="hidden" id="clientDataJSON" name="clientDataJSON" />
        <input type="hidden" id="authenticatorData" name="authenticatorData" />
        <input type="hidden" id="signature" name="signature" />
        <input type="hidden" id="credentialId" name="credentialId" />
        <input type="hidden" id="userHandle" name="userHandle" />
        <input type="hidden" id="error" name="error" />
      </form>
      {!!known?.length && (
        <form id="authn_select" hidden>
          {known.map((id) => (
            <input key={id} type="hidden" name="authn_use_chk" readOnly value={id} />
          ))}
        </form>
      )}
    </>
  );
}

export function Passkey({ kcContext }: Page<"webauthn-authenticate.ftl">) {
  const { url, authenticators } = kcContext;
  const [asks, setAsks] = useState(false);
  usePasskey({ authButtonId: PASSKEY_BUTTON, kcContext, i18n });
  return (
    <Stage kcContext={kcContext} title={say("kdsPasskeyTitle")} lead={say("kdsPasskeyLead")}>
      <ActionRow
        id={PASSKEY_BUTTON}
        type="button"
        onClick={() => setAsks(true)}
        tile={<IconTile tint="copper" icon={<FingerprintPattern />} waits={asks} />}
        title={say("kdsPasskeyUse")}
        detail={asks ? say("kdsPasskeyWaiting") : undefined}
      />
      <PasskeyForms
        action={url.loginAction}
        known={authenticators.authenticators.map((one) => one.credentialId)}
      />
    </Stage>
  );
}

function computerName(): string {
  const agent = navigator.userAgent;
  for (const name of ["iPhone", "iPad", "Android", "Mac", "Windows", "Linux"])
    if (agent.includes(name)) return name;
  return "";
}

export function NewPasskey({ kcContext }: Page<"webauthn-register.ftl">) {
  const { url, isSetRetry, isAppInitiatedAction } = kcContext;
  const [asks, setAsks] = useState(false);
  const name = useRef<HTMLInputElement>(null);
  useNewPasskey({ authButtonId: PASSKEY_BUTTON, kcContext, i18n });
  useEffect(() => {
    const box = window.prompt;
    window.prompt = (_question, first) => name.current?.value.trim() || first || "";
    return () => {
      window.prompt = box;
    };
  }, []);
  return (
    <Stage
      kcContext={kcContext}
      title={say("kdsPasskeyNewTitle")}
      lead={say("kdsPasskeyNewLead")}
      quiet={kcContext.message?.type === "warning"}
      below={
        !isSetRetry &&
        isAppInitiatedAction && (
          <form action={url.loginAction} id="kc-webauthn-settings-form" method="post">
            <button
              type="submit"
              id="cancelWebAuthnAIA"
              name="cancel-aia"
              value="true"
              className={quietLink}
            >
              {say("kdsNotNow")}
            </button>
          </form>
        )
      }
    >
      <form id="register" action={url.loginAction} method="post">
        <TextRow
          ref={name}
          id="passkey-name"
          label={say("kdsPasskeyName")}
          defaultValue={computerName()}
          autoComplete="off"
          maxLength={64}
          onKeyDown={(event) => {
            if (event.key !== "Enter" || composingKey(event)) return;
            event.preventDefault();
            document.getElementById(PASSKEY_BUTTON)?.click();
          }}
        />
        <ActionRow
          id={PASSKEY_BUTTON}
          type="button"
          onClick={() => setAsks(true)}
          tile={<IconTile tint="copper" icon={<FingerprintPattern />} waits={asks} />}
          title={say("kdsPasskeyCreate")}
          detail={asks ? say("kdsPasskeyWaiting") : undefined}
        />
        <SignOutOthers shown={!!isAppInitiatedAction} label={say("kdsSignOutOthers")} />
        <input type="hidden" id="clientDataJSON" name="clientDataJSON" />
        <input type="hidden" id="attestationObject" name="attestationObject" />
        <input type="hidden" id="publicKeyCredentialId" name="publicKeyCredentialId" />
        <input type="hidden" id="authenticatorLabel" name="authenticatorLabel" />
        <input type="hidden" id="transports" name="transports" />
        <input type="hidden" id="authenticatorAttachment" name="authenticatorAttachment" />
        <input type="hidden" id="error" name="error" />
      </form>
    </Stage>
  );
}

export function PasskeyFailed({ kcContext }: Page<"webauthn-error.ftl">) {
  const { url, isAppInitiatedAction, execution } = kcContext;
  return (
    <Stage
      kcContext={kcContext}
      title={say("kdsPasskeyFailedTitle")}
      sign="failed"
      below={
        isAppInitiatedAction && (
          <form action={url.loginAction} id="kc-webauthn-settings-form" method="post">
            <button
              type="submit"
              id="cancelWebAuthnAIA"
              name="cancel-aia"
              value="true"
              className={quietLink}
            >
              {say("kdsCancel")}
            </button>
          </form>
        )
      }
    >
      <form id="kc-error-credential-form" action={url.loginAction} method="post">
        <ActionRow
          id="kc-try-again"
          tile={<IconTile tint="copper" icon={<RotateCw />} />}
          title={say("kdsTryAgain")}
        />
        <input type="hidden" id="executionValue" name="authenticationExecution" value={execution} />
        <input type="hidden" id="isSetRetry" name="isSetRetry" value="retry" />
      </form>
    </Stage>
  );
}
