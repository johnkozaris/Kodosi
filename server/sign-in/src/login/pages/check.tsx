import { useEffect, useRef } from "react";

import { buttonClass } from "../../parts/button";
import { cn } from "../../parts/cn";
import { rule } from "../../parts/rows";
import { QuietLink } from "../../parts/text";
import { PersonCheckRow, usePersonCheck } from "../captcha";
import { say } from "../i18n";
import { Stage } from "../stage";
import type { Page } from "./props";

export function CheckPage({
  kcContext,
}: Page<"turnstile-form.ftl" | "turnstile-registration-form.ftl">) {
  const { url } = kcContext;
  const form = "kc-turnstile-form";
  const check = usePersonCheck(kcContext, form);
  const body = useRef<HTMLFormElement>(null);
  const reset = "isResetFlow" in kcContext && kcContext.isResetFlow;
  const joins =
    kcContext.pageId === "turnstile-registration-form.ftl" ||
    ("isRegistrationFlow" in kcContext && kcContext.isRegistrationFlow);

  const stopped = check.refused && !check.retried;
  useEffect(() => {
    if (check.passed && check.config && !stopped) body.current?.requestSubmit();
  }, [check.passed, check.config, stopped]);

  return (
    <Stage
      kcContext={kcContext}
      title={say(reset ? "kdsForgotTitle" : joins ? "kdsJoinTitle" : "kdsSignIn")}
      lead={say("kdsPersonCheckLead")}
      wrong={stopped}
      quiet={check.refused}
      waits={!check.passed && !check.failed}
      below={<QuietLink href={url.loginUrl}>{say("kdsBackToSignIn")}</QuietLink>}
    >
      <form ref={body} id={form} action={url.loginAction} method="post" onSubmit={check.hold}>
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
