import { Check, Mail, SquareArrowUpRightExit } from "lucide-react";
import { useEffect, useState } from "react";

import { CodeCells } from "../../parts/code";
import { ActionRow, Go, TextRow } from "../../parts/rows";
import { QuietButton, QuietLink } from "../../parts/text";
import { IconTile } from "../../parts/tile";
import { say } from "../i18n";
import type { Page } from "../KcContext";
import { Stage } from "../stage";

const INBOXES = [
  { name: "Gmail", href: "https://mail.google.com/", ends: ["gmail.com", "googlemail.com"] },
  {
    name: "Outlook",
    href: "https://outlook.live.com/mail/",
    ends: ["outlook.com", "hotmail.com", "live.com", "msn.com"],
  },
  { name: "iCloud Mail", href: "https://www.icloud.com/mail", ends: ["icloud.com", "me.com"] },
  {
    name: "Proton Mail",
    href: "https://mail.proton.me/",
    ends: ["proton.me", "protonmail.com", "pm.me"],
  },
  { name: "Yahoo Mail", href: "https://mail.yahoo.com/", ends: ["yahoo.com", "ymail.com"] },
  { name: "Fastmail", href: "https://app.fastmail.com/", ends: ["fastmail.com", "fastmail.fm"] },
];

function inboxOf(address: string | undefined) {
  const domain = address?.split("@")[1]?.trim().toLowerCase();
  return domain ? INBOXES.find((one) => one.ends.includes(domain)) : undefined;
}

const SENT_SHOWN = 3;

/** The seconds that this page is open, up to `end`, also when the computer slept meanwhile. */
function useSeconds(end: number): number {
  const [seconds, setSeconds] = useState(0);
  const counts = seconds < end;
  useEffect(() => {
    if (!counts) return;
    const start = Date.now();
    const steadyStart = performance.now();
    const timer = window.setInterval(() => {
      const passed = Math.max(Date.now() - start, performance.now() - steadyStart);
      setSeconds(Math.round(passed / 1000));
    }, 1000);
    return () => clearInterval(timer);
  }, [counts]);
  return seconds;
}

export function Email({
  url,
  messagesPerField,
  kodosiFlow,
  kodosiEmail,
  kodosiBack,
}: Page<"kodosi-email.ftl">) {
  const problem = messagesPerField.getFirstError("email");
  const form = "kodosi-email-form";
  return (
    <Stage
      title={say("kdsEmailTitle")}
      lead={say("kdsEmailLead")}
      problem={problem}
      below={
        <>
          {kodosiBack && (
            <QuietButton type="submit" form={form} name="back" value="true">
              {say("kdsBack")}
            </QuietButton>
          )}
          {kodosiFlow === "sign-up" && (
            <QuietLink href={url.loginUrl}>{say("kdsHaveAccount")}</QuietLink>
          )}
        </>
      }
    >
      <form id={form} action={url.loginAction} method="post" noValidate>
        <TextRow
          id="email"
          name="email"
          type="email"
          label={say("kdsEmail")}
          defaultValue={kodosiEmail ?? ""}
          autoFocus
          autoComplete="email"
          required
          invalid={!!problem}
          end={<Go label={say("kdsSendCode")} />}
        />
      </form>
    </Stage>
  );
}

export function MailCode({
  url,
  messagesPerField,
  kodosiLogin,
  kodosiFlow,
  kodosiEmail,
  kodosiDigits,
  kodosiWait,
  kodosiResent,
}: Page<"kodosi-code.ftl">) {
  // Keycloakify finds the field in this call.
  const problem = messagesPerField.getFirstError("code");
  const form = "kodosi-code-form";
  const reset = kodosiFlow === "reset";
  const recipient = reset ? kodosiLogin : kodosiEmail;
  const inbox = inboxOf(recipient);
  const seconds = useSeconds(Math.max(kodosiWait, kodosiResent ? SENT_SHOWN : 0));
  const wait = Math.max(0, kodosiWait - seconds);
  const sent = kodosiResent && seconds < SENT_SHOWN;
  return (
    <Stage
      title={say("kdsMailCodeTitle")}
      lead={recipient && say(reset ? "kdsMailCodeLeadReset" : "kdsMailCodeLead", recipient)}
      problem={problem}
      below={
        reset ? (
          <QuietLink href={url.loginUrl}>{say("kdsBackToSignIn")}</QuietLink>
        ) : (
          <QuietButton type="submit" form={form} name="other" value="true">
            {say("kdsOtherEmail")}
          </QuietButton>
        )
      }
    >
      <form id={form} action={url.loginAction} method="post" noValidate>
        <CodeCells
          id="code"
          name="code"
          length={kodosiDigits}
          half
          label={say("kdsMailCode")}
          invalid={!!problem}
          autoFocus
        />
        {inbox && (
          <ActionRow
            href={inbox.href}
            target="_blank"
            rel="noreferrer"
            tile={<IconTile tint="teal" icon={<Mail />} waits />}
            title={say("kdsOpenMail", inbox.name)}
            end={<SquareArrowUpRightExit className="size-4 shrink-0 text-ink-faint" />}
          />
        )}
        <ActionRow
          {...(sent || wait > 0
            ? { type: "button", disabled: true }
            : { name: "resend", value: "true" })}
          tile={<IconTile tint={sent ? "green" : "teal"} icon={sent ? <Check /> : <Mail />} />}
          title={
            sent ? (
              <span className="pop inline-block">{say("kdsSentAgain")}</span>
            ) : (
              say("kdsSendNewCode")
            )
          }
          detail={wait > 0 && <span className="tabular-nums">{say("kdsSendAgainIn", wait)}</span>}
        />
      </form>
    </Stage>
  );
}
