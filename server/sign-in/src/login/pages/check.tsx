import { buttonClass } from "../../parts/button";
import { cn } from "../../parts/cn";
import { rule } from "../../parts/rows";
import { QuietLink } from "../../parts/text";
import { PersonCheckRow, usePersonCheck } from "../captcha";
import { say } from "../i18n";
import type { Page } from "../KcContext";
import { Stage } from "../stage";

/** Goes on by itself when the check has passed. */
export function CheckPage(
  kcContext: Page<"turnstile-form.ftl" | "turnstile-registration-form.ftl">,
) {
  const { url, pageId, isResetFlow, isRegistrationFlow } = kcContext;
  const joins = pageId === "turnstile-registration-form.ftl" || isRegistrationFlow;
  const form = "kc-turnstile-form";
  const check = usePersonCheck(kcContext, form, { atOnce: true });
  return (
    <Stage
      title={say(isResetFlow ? "kdsForgotTitle" : joins ? "kdsJoinTitle" : "kdsSignIn")}
      lead={say("kdsPersonCheckLead")}
      check={check}
      below={<QuietLink href={url.loginUrl}>{say("kdsBackToSignIn")}</QuietLink>}
    >
      <form id={form} action={url.loginAction} method="post" onSubmit={check.hold}>
        <PersonCheckRow check={check} />
        <div className={cn(rule, "p-3")}>
          <button
            type="submit"
            name="login"
            id="kc-login"
            value="true"
            className={buttonClass({ variant: "primary", size: "lg", className: "w-full" })}
          >
            {say("kdsContinue")}
          </button>
        </div>
      </form>
    </Stage>
  );
}
