import { Check } from "lucide-react";
import { useEffect, useState } from "react";

import { buttonClass } from "../../parts/button";
import { cn } from "../../parts/cn";
import { CodeCells, CodeTiles } from "../../parts/code";
import { rule } from "../../parts/rows";
import { QuietLink } from "../../parts/text";
import { codeFromApp, dropCode, heldCode, keepCode } from "../device";
import { say, sayKey } from "../i18n";
import { Stage } from "../stage";
import type { Page } from "./props";

const FIELD = "device_user_code";

export function DeviceCode({ kcContext }: Page<"login-oauth2-device-verify-user-code.ftl">) {
  const { url, message } = kcContext;
  const wrong = message?.type === "error";
  const [fromApp] = useState(() => (wrong ? null : codeFromApp()));
  useEffect(dropCode, []);
  return (
    <Stage
      kcContext={kcContext}
      title={say("kdsDeviceTitle")}
      lead={say("kdsDeviceLead")}
      wrong={wrong}
      problem={wrong ? message.summary : undefined}
      quiet={wrong}
    >
      <form
        id="kc-user-verify-device-user-code-form"
        action={url.oauth2DeviceVerificationAction}
        method="post"
        noValidate
        onSubmit={(event) => {
          const typed = new FormData(event.currentTarget).get(FIELD);
          keepCode(typeof typed === "string" ? typed : "");
        }}
      >
        <CodeCells
          id="device-user-code"
          name={FIELD}
          length={8}
          kind="letters"
          half
          label={say("kdsCodeFromApp")}
          invalid={wrong}
          given={fromApp}
          autoFocus={!fromApp}
        />
      </form>
    </Stage>
  );
}

export function Grant({ kcContext }: Page<"login-oauth-grant.ftl">) {
  const { url, oauth, client } = kcContext;
  const program = client.name ? sayKey(client.name) : client.clientId;
  const app = client.attributes["oauth2.device.authorization.grant.enabled"] === "true";
  const code = app ? heldCode() : null;
  const { tosUri, policyUri } = client.attributes;
  return (
    <Stage
      kcContext={kcContext}
      title={code ? say("kdsCheckTitle") : say(app ? "kdsConnectTitle" : "kdsGrantTitle", program)}
      lead={code ? say("kdsCheckLead", program) : app ? say("kdsConnectLead", program) : undefined}
      below={
        (tosUri || policyUri) && (
          <span className="flex gap-5">
            {tosUri && (
              <QuietLink href={tosUri} target="_blank" rel="noreferrer">
                {say("oauthGrantTos")}
              </QuietLink>
            )}
            {policyUri && (
              <QuietLink href={policyUri} target="_blank" rel="noreferrer">
                {say("oauthGrantPolicy")}
              </QuietLink>
            )}
          </span>
        )
      }
    >
      {code && (
        <div className="flex justify-center px-4 pt-7 pb-3">
          <CodeTiles code={code} label={say("kdsCodeFromApp")} />
        </div>
      )}
      <div className="px-[18px] pt-4 pb-3.5">
        <p className="text-footnote text-ink-muted">{say("kdsGets", program)}</p>
        <ul className="mt-1.5">
          {oauth.clientScopesRequested.map((scope) => (
            <li
              key={scope.consentScreenText + (scope.dynamicScopeParameter ?? "")}
              className="flex items-start gap-2.5 py-1 text-[14.5px] text-ink"
            >
              <Check className="mt-[3px] size-4 shrink-0 text-ink-faint" strokeWidth={2.4} />
              <span>
                {sayKey(scope.consentScreenText)}
                {scope.dynamicScopeParameter && (
                  <span className="text-ink-muted">: {scope.dynamicScopeParameter}</span>
                )}
              </span>
            </li>
          ))}
        </ul>
      </div>
      <form
        action={url.oauthAction}
        method="post"
        className={cn(rule, "flex justify-end gap-2 p-3")}
      >
        <input type="hidden" name="code" value={oauth.code} />
        <button
          type="submit"
          name="cancel"
          id="kc-cancel"
          value="true"
          className={buttonClass({ variant: "ghost" })}
        >
          {say(code ? "kdsNotSame" : "kdsCancel")}
        </button>{" "}
        {/* Without autofocus, a stray keypress cannot connect a computer. */}
        <button
          type="submit"
          name="accept"
          id="kc-login"
          value="true"
          className={buttonClass({ variant: "primary", className: "px-6" })}
        >
          {say(app ? "kdsConnect" : "kdsGrantAllow")}
        </button>
      </form>
    </Stage>
  );
}
