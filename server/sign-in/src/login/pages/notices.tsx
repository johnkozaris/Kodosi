import {
  ArrowRight,
  DoorClosed,
  LogOut,
  MessageSquareText,
  RotateCcw,
  SquareTerminal,
  Trash,
  UserRoundX,
} from "lucide-react";
import { useEffect } from "react";

import { buttonClass } from "../../parts/button";
import { cn } from "../../parts/cn";
import { ActionRow, rule } from "../../parts/rows";
import { QuietLink, quietLink } from "../../parts/text";
import { IconTile } from "../../parts/tile";
import { dropCode } from "../device";
import { isMessage, plain, say, sayKey } from "../i18n";
import { Stage } from "../stage";
import type { Page } from "./props";

function Connected({ kcContext }: Page<"info.ftl">) {
  useEffect(dropCode, []);
  return (
    <Stage
      kcContext={kcContext}
      title={say("kdsDoneTitle")}
      lead={say("kdsDoneLead")}
      sign="done"
      banner
      quiet
      foot={
        <p className="rise font-mono text-caption text-ink-muted [animation-delay:0.5s]">
          {say("kdsTagline")}
        </p>
      }
    />
  );
}

function Deleted({ kcContext }: Page<"info.ftl">) {
  useEffect(dropCode, []);
  return (
    <Stage
      kcContext={kcContext}
      title={say("kdsDeletedTitle")}
      lead={say("kdsDeletedLead")}
      quiet
    />
  );
}

function Denied({ kcContext }: Page<"info.ftl" | "error.ftl">) {
  useEffect(dropCode, []);
  return (
    <Stage kcContext={kcContext} title={say("kdsDeniedTitle")} lead={say("kdsDeniedLead")} quiet />
  );
}

export function Info({ kcContext }: Page<"info.ftl">) {
  const { messageHeader, message, requiredActions, skipLink, pageRedirectUri, actionUri } =
    kcContext;
  const client = kcContext.client as typeof kcContext.client | undefined;
  if (isMessage(messageHeader, "oauth2DeviceVerificationCompleteHeader"))
    return <Connected kcContext={kcContext} />;
  if (isMessage(message.summary, "userDeletedSuccessfully"))
    return <Deleted kcContext={kcContext} />;
  if (isMessage(message.summary, "oauth2DeviceConsentDeniedMessage"))
    return <Denied kcContext={kcContext} />;

  const failed = isMessage(messageHeader, "oauth2DeviceVerificationFailedHeader");
  const program = client?.name ? sayKey(client.name) : "Kodosi";
  const steps = requiredActions?.map((step) => sayKey(`requiredAction.${step}`)).join(", ");
  const on = skipLink
    ? undefined
    : pageRedirectUri
      ? { href: pageRedirectUri, label: say("kdsBackTo", program) }
      : actionUri
        ? { href: actionUri, label: say("kdsContinue") }
        : client?.baseUrl
          ? { href: client.baseUrl, label: say("kdsBackTo", program) }
          : undefined;
  const said = plain(messageHeader ? sayKey(messageHeader) : message.summary).trim();
  const short = said.length <= 34;
  const title = short ? said.replace(/\.$/, "") : say(on ? "kdsOneMoreStep" : "kdsNoteTitle");
  const more = messageHeader ? plain(message.summary) : steps;
  const out = location.pathname.includes("/openid-connect/logout");
  return (
    <Stage
      kcContext={kcContext}
      title={title}
      lead={short ? more : [said, more].filter(Boolean).join(" ")}
      {...(failed
        ? { sign: "failed" as const }
        : message.type === "success" && !out
          ? { sign: "done" as const }
          : {})}
      quiet
    >
      {on && (
        <ActionRow
          href={on.href}
          tile={<IconTile tint="copper" icon={<ArrowRight />} />}
          title={on.label}
        />
      )}
    </Stage>
  );
}

export function Failure({ kcContext }: Page<"error.ftl">) {
  const { message, client, skipLink } = kcContext;
  useEffect(dropCode, []);
  if (isMessage(message.summary, "oauth2DeviceConsentDeniedMessage"))
    return <Denied kcContext={kcContext} />;
  return (
    <Stage
      kcContext={kcContext}
      title={say("kdsErrorTitle")}
      lead={plain(message.summary)}
      sign="failed"
      quiet
    >
      {!skipLink && client?.baseUrl && (
        <ActionRow
          href={client.baseUrl}
          id="backToApplication"
          tile={<IconTile tint="copper" icon={<ArrowRight />} />}
          title={say("kdsBackTo", client.name ? sayKey(client.name) : "Kodosi")}
        />
      )}
    </Stage>
  );
}

export function Expired({ kcContext }: Page<"login-page-expired.ftl">) {
  const { url } = kcContext;
  return (
    <Stage kcContext={kcContext} title={say("kdsExpiredTitle")}>
      <ActionRow
        href={url.loginRestartFlowUrl}
        id="loginRestartLink"
        tile={<IconTile tint="copper" icon={<RotateCcw />} />}
        title={say("kdsStartAgain")}
      />
      <ActionRow
        href={url.loginAction}
        id="loginContinueLink"
        tile={<IconTile tint="shell" icon={<ArrowRight />} />}
        title={say("kdsContinueWhere")}
      />
    </Stage>
  );
}

export function SignOut({ kcContext }: Page<"logout-confirm.ftl">) {
  const { url, logoutConfirm } = kcContext;
  const client = kcContext.client as typeof kcContext.client | undefined;
  return (
    <Stage
      kcContext={kcContext}
      title={say("kdsSignOutTitle")}
      below={
        !logoutConfirm.skipLink &&
        client?.baseUrl && (
          <QuietLink href={client.baseUrl}>
            {say("kdsBackTo", client.name ? sayKey(client.name) : "Kodosi")}
          </QuietLink>
        )
      }
    >
      <form action={url.logoutConfirmAction} method="post">
        <ActionRow
          name="confirmLogout"
          id="kc-logout"
          value="true"
          tile={<IconTile tint="shell" icon={<LogOut />} />}
          title={say("kdsSignOut")}
        />
        <input type="hidden" name="session_code" value={logoutConfirm.code} />
      </form>
    </Stage>
  );
}

export function RemoveWay({ kcContext }: Page<"delete-credential.ftl">) {
  const { url, credentialLabel } = kcContext;
  const form = "kc-delete-credential";
  return (
    <Stage
      kcContext={kcContext}
      tab={say("kdsRemove")}
      title={say("kdsRemoveTitle", credentialLabel)}
      below={
        <button type="submit" form={form} name="cancel-aia" value="true" className={quietLink}>
          {say("kdsCancel")}
        </button>
      }
    >
      <form id={form} action={url.loginAction} method="post">
        <ActionRow
          name="accept"
          id="kc-accept"
          value="true"
          tile={<IconTile tint="red" icon={<Trash />} />}
          title={say("kdsRemove")}
        />
      </form>
    </Stage>
  );
}

export function DeleteAccount({ kcContext }: Page<"delete-account-confirm.ftl">) {
  const { url, triggered_from_aia } = kcContext;
  const form = "kc-delete-account";
  const lines = [
    { icon: UserRoundX, text: say("kdsDeleteGoes") },
    { icon: DoorClosed, text: say("kdsDeleteProjects") },
    { icon: MessageSquareText, text: say("kdsDeleteWords") },
    { icon: SquareTerminal, text: say("kdsDeleteSessions") },
  ];
  return (
    <Stage
      kcContext={kcContext}
      title={say("kdsDeleteTitle")}
      lead={say("kdsDeleteLead")}
      below={
        triggered_from_aia && (
          <button type="submit" form={form} name="cancel-aia" value="true" className={quietLink}>
            {say("kdsKeepAccount")}
          </button>
        )
      }
    >
      <ul className="flex flex-col gap-3 px-[18px] pt-5 pb-4">
        {lines.map(({ icon: Icon, text }, i) => (
          <li
            key={text}
            className="rise flex items-start gap-3 text-[14.5px] leading-[21px] text-ink"
            style={{ animationDelay: `${80 + i * 60}ms` }}
          >
            <Icon
              className="mt-0.5 size-[17px] shrink-0 text-ink-muted"
              strokeWidth={2}
              aria-hidden
            />
            <span>{text}</span>
          </li>
        ))}
      </ul>
      <form id={form} action={url.loginAction} method="post" className={cn(rule, "p-3")}>
        {/* Without autofocus, a stray keypress cannot delete the account. */}
        <button
          type="submit"
          id="kc-delete"
          className={buttonClass({ variant: "danger", size: "lg", className: "w-full" })}
        >
          <Trash />
          {say("kdsDelete")}
        </button>
      </form>
    </Stage>
  );
}
