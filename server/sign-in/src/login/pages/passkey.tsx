import { useScript as usePasskey } from "keycloakify/login/pages/WebauthnAuthenticate.useScript";
import { useScript as useNewPasskey } from "keycloakify/login/pages/WebauthnRegister.useScript";
import { FingerprintPattern, RotateCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";

import { ActionRow, composingKey, SignOutOthers, TextRow } from "../../parts/rows";
import { CancelAction } from "../../parts/text";
import { IconTile } from "../../parts/tile";
import { i18n, say } from "../i18n";
import type { Page } from "../KcContext";
import { Stage } from "../stage";

export const PASSKEY_BUTTON = "authenticateWebAuthnButton";

/** Keycloak's passkey scripts write their result into these forms and send them. */
export function PasskeyForms({
  url,
  authenticators,
}: {
  url: { loginAction: string };
  authenticators?: { authenticators: { credentialId: string }[] } | undefined;
}) {
  const known = authenticators?.authenticators ?? [];
  return (
    <>
      <form id="webauth" action={url.loginAction} method="post" hidden>
        <input type="hidden" id="clientDataJSON" name="clientDataJSON" />
        <input type="hidden" id="authenticatorData" name="authenticatorData" />
        <input type="hidden" id="signature" name="signature" />
        <input type="hidden" id="credentialId" name="credentialId" />
        <input type="hidden" id="userHandle" name="userHandle" />
        <input type="hidden" id="error" name="error" />
      </form>
      {known.length > 0 && (
        <form id="authn_select" hidden>
          {known.map(({ credentialId: id }) => (
            <input key={id} type="hidden" name="authn_use_chk" readOnly value={id} />
          ))}
        </form>
      )}
    </>
  );
}

function AskPasskey({ title }: { title: string }) {
  const [asks, setAsks] = useState(false);
  return (
    <ActionRow
      id={PASSKEY_BUTTON}
      type="button"
      onClick={() => setAsks(true)}
      tile={<IconTile tint="copper" icon={<FingerprintPattern />} waits={asks} />}
      title={title}
      detail={asks && say("kdsPasskeyWaiting")}
    />
  );
}

function CancelPasskey({ url, children }: { url: { loginAction: string }; children?: string }) {
  return (
    <form action={url.loginAction} id="kc-webauthn-settings-form" method="post">
      <CancelAction id="cancelWebAuthnAIA">{children}</CancelAction>
    </form>
  );
}

export function Passkey(kcContext: Page<"webauthn-authenticate.ftl">) {
  usePasskey({ authButtonId: PASSKEY_BUTTON, kcContext, i18n });
  return (
    <Stage title={say("kdsPasskeyTitle")} lead={say("kdsPasskeyLead")}>
      <AskPasskey title={say("kdsPasskeyUse")} />
      <PasskeyForms {...kcContext} />
    </Stage>
  );
}

function computerName(): string {
  const agent = navigator.userAgent;
  for (const name of ["iPhone", "iPad", "Android", "Mac", "Windows", "Linux"])
    if (agent.includes(name)) return name;
  return "";
}

export function NewPasskey(kcContext: Page<"webauthn-register.ftl">) {
  const { url, isSetRetry, isAppInitiatedAction } = kcContext;
  const name = useRef<HTMLInputElement>(null);
  useNewPasskey({ authButtonId: PASSKEY_BUTTON, kcContext, i18n });
  // Keycloak's script asks for the name of the passkey in a dialog. The page has a field for it.
  useEffect(() => {
    window.prompt = () => name.current?.value.trim() || say("kdsWayPasskey");
  }, []);
  return (
    <Stage
      title={say("kdsPasskeyNewTitle")}
      lead={say("kdsPasskeyNewLead")}
      below={
        !isSetRetry &&
        isAppInitiatedAction && <CancelPasskey url={url}>{say("kdsNotNow")}</CancelPasskey>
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
        <AskPasskey title={say("kdsPasskeyCreate")} />
        <SignOutOthers shown={isAppInitiatedAction} />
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

export function PasskeyFailed({
  url,
  isAppInitiatedAction,
  execution,
}: Page<"webauthn-error.ftl">) {
  return (
    <Stage
      title={say("kdsPasskeyFailedTitle")}
      sign="failed"
      below={isAppInitiatedAction && <CancelPasskey url={url} />}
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
