import {
  FingerprintPattern,
  KeyRound,
  LifeBuoy,
  LinkHorizontal,
  Smartphone,
  Undo2,
  UserRound,
} from "lucide-react";
import type { ReactNode } from "react";

import { ActionRow } from "../../parts/rows";
import { IconTile, type Tint } from "../../parts/tile";
import { say, sayKey, valueIn } from "../i18n";
import { Stage } from "../stage";
import type { Page } from "./props";

function wayOf(name: string): { title: string; icon: ReactNode; tint: Tint } {
  if (/webauthn|passkey/.test(name))
    return { title: say("kdsWayPasskey"), icon: <FingerprintPattern />, tint: "copper" };
  if (/recovery/.test(name))
    return { title: say("kdsWayRecovery"), icon: <LifeBuoy />, tint: "teal" };
  if (/otp/.test(name))
    return { title: say("kdsWayAuthenticator"), icon: <Smartphone />, tint: "violet" };
  if (/password/.test(name))
    return { title: say("kdsWayPassword"), icon: <KeyRound />, tint: "shell" };
  return { title: sayKey(name), icon: <KeyRound />, tint: "graphite" };
}

export function Ways({ kcContext }: Page<"select-authenticator.ftl">) {
  const { url, auth } = kcContext;
  return (
    <Stage kcContext={kcContext} title={say("kdsWaysTitle")}>
      <form id="kc-select-credential-form" action={url.loginAction} method="post">
        {auth.authenticationSelections.map((selection) => {
          const way = wayOf(selection.displayName);
          return (
            <ActionRow
              key={selection.authExecId}
              name="authenticationExecution"
              value={selection.authExecId}
              tile={<IconTile tint={way.tint} icon={way.icon} />}
              title={way.title}
            />
          );
        })}
      </form>
    </Stage>
  );
}

function duplicateOf(said: string | undefined): { detail: string; value: string } {
  for (const detail of ["username", "email"]) {
    const value = valueIn(said, "federatedIdentityConfirmLinkMessage", detail);
    if (value !== undefined) return { detail, value };
  }
  return { detail: "email", value: "" };
}

export function LinkAccount({ kcContext }: Page<"login-idp-link-confirm.ftl">) {
  const { url, idpAlias, message } = kcContext;
  const service = (kcContext as { idpDisplayName?: string }).idpDisplayName || idpAlias;
  const { detail, value } = duplicateOf(message?.summary);
  const taken = detail === "username" && !!value;
  const link = (
    <ActionRow
      key="link"
      name="submitAction"
      id="linkAccount"
      value="linkAccount"
      tile={<IconTile tint={taken ? "shell" : "copper"} icon={<LinkHorizontal />} />}
      title={taken ? say("kdsLinkAddTo", service, value) : say("kdsLinkAdd")}
    />
  );
  const review = (
    <ActionRow
      key="review"
      name="submitAction"
      id="updateProfile"
      value="updateProfile"
      tile={<IconTile tint={taken ? "copper" : "shell"} icon={<UserRound />} />}
      title={say(taken ? "kdsLinkOtherName" : "kdsLinkReview")}
    />
  );
  return (
    <Stage
      kcContext={kcContext}
      {...(taken ? { tab: say("kdsHandleTakenTab") } : {})}
      title={
        taken ? (
          <>
            <span className="text-accent-strong">@{value}</span> {say("kdsHandleTaken")}
          </>
        ) : (
          say("kdsLinkTitle", service)
        )
      }
      lead={
        taken
          ? say("kdsHandleTakenLead", service)
          : value
            ? say("kdsLinkLeadOf", value)
            : say("kdsLinkLead")
      }
      quiet
    >
      <form id="kc-register-form" action={url.loginAction} method="post">
        {taken ? [review, link] : [link, review]}
      </form>
    </Stage>
  );
}

export function ReplaceLink({ kcContext }: Page<"login-idp-link-confirm-override.ftl">) {
  const { url, idpDisplayName, brokerContext, message } = kcContext;
  const linked = valueIn(
    message?.summary,
    "federatedIdentityConfirmOverrideMessage",
    "",
    "",
    "",
    "",
  );
  const next = brokerContext?.username;
  return (
    <Stage
      kcContext={kcContext}
      title={say("kdsReplaceTitle", idpDisplayName)}
      lead={linked ? say("kdsReplaceLead", linked) : say("kdsReplaceLeadPlain", idpDisplayName)}
      quiet
    >
      <form id="kc-register-form" action={url.loginAction} method="post">
        <ActionRow
          name="submitAction"
          id="confirmOverride"
          value="confirmOverride"
          tile={<IconTile tint="copper" icon={<LinkHorizontal />} />}
          title={next ? say("kdsReplaceUse", next) : say("kdsLinkAdd")}
        />
        <ActionRow
          href={url.loginRestartFlowUrl}
          id="loginRestartLink"
          tile={<IconTile tint="shell" icon={<Undo2 />} />}
          title={linked ? say("kdsReplaceKeep", linked) : say("kdsReplaceKeepPlain")}
        />
      </form>
    </Stage>
  );
}
