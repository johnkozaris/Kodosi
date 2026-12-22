import { use, useMemo, useState } from "react";

import { buttonClass } from "../../parts/button";
import { cn } from "../../parts/cn";
import { rule, SwitchRow } from "../../parts/rows";
import { QuietButton } from "../../parts/text";
import { say } from "../i18n";
import type { Page } from "../KcContext";
import { Stage } from "../stage";

let renderer: Promise<typeof import("../sanitize-terms")> | undefined;

function loadTerms() {
  renderer ??= import("../sanitize-terms");
  return renderer;
}

function useTerms() {
  const { sanitizeTerms } = use(loadTerms());
  const text = say("termsText").trim();
  return useMemo(() => sanitizeTerms(text), [sanitizeTerms, text]);
}

/** The switch of the join page. Short terms stand under it, long ones open below. */
export function AcceptTerms({
  accepted,
  onChange,
  invalid,
}: {
  accepted: boolean;
  onChange: (accepted: boolean) => void;
  invalid: boolean;
}) {
  const [reads, setReads] = useState(false);
  const { html, short } = useTerms();
  return (
    <>
      <SwitchRow
        id="termsAccepted"
        name="termsAccepted"
        label={
          <>
            {say("kdsAcceptTerms")}
            {html && short && (
              <span
                className="prose-terms mt-0.5 block text-footnote text-ink-muted"
                dangerouslySetInnerHTML={{ __html: html }}
              />
            )}
            {html && !short && (
              <QuietButton
                aria-expanded={reads}
                aria-controls="kc-registration-terms-text"
                onClick={(event) => {
                  event.preventDefault();
                  setReads((now) => !now);
                }}
                className="ml-2"
              >
                {say("kdsReadTerms")}
              </QuietButton>
            )}
          </>
        }
        checked={accepted}
        onChange={(event) => onChange(event.target.checked)}
        invalid={invalid}
      />
      {reads && (
        <div
          id="kc-registration-terms-text"
          className={cn(
            rule,
            "prose-terms resolve max-h-[36vh] overflow-y-auto px-[18px] py-4 text-[14px]",
          )}
          dangerouslySetInnerHTML={{ __html: html }}
        />
      )}
    </>
  );
}

export function Terms({ url }: Page<"terms.ftl">) {
  const { html } = useTerms();
  return (
    <Stage title={say("kdsTermsTitle")} wide>
      {html && (
        <div
          className="prose-terms max-h-[42vh] overflow-y-auto px-5 py-5 text-[14.5px]"
          dangerouslySetInnerHTML={{ __html: html }}
        />
      )}
      <form
        action={url.loginAction}
        method="post"
        className={cn("flex justify-end gap-2 p-3", html && rule)}
      >
        <button
          type="submit"
          name="cancel"
          id="kc-decline"
          value="true"
          className={buttonClass({ variant: "ghost" })}
        >
          {say("kdsDecline")}
        </button>
        <button
          type="submit"
          name="accept"
          id="kc-accept"
          value="true"
          className={buttonClass({ variant: "primary", className: "px-6" })}
        >
          {say("kdsAccept")}
        </button>
      </form>
    </Stage>
  );
}
