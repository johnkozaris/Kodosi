import { RotateCw, TriangleExclamationPoint } from "lucide-react";
import { type SubmitEvent, useEffect, useEffectEvent, useRef, useState } from "react";
import { flushSync } from "react-dom";

import { cn } from "../parts/cn";
import { RowAction, rule } from "../parts/rows";
import { isMessage, say } from "./i18n";
import type { KcContext } from "./KcContext";

interface Config {
  service: "recaptcha" | "turnstile";
  siteKey: string;
  action?: string | undefined;
  language?: string | undefined;
  /** Whether the service draws a box. reCAPTCHA can also ask when the button is pressed. */
  widget: boolean;
}

/** What Keycloak's reCAPTCHA and the two Turnstile providers put into a page. */
interface Given {
  recaptchaRequired?: boolean;
  recaptchaVisible?: boolean;
  recaptchaSiteKey?: string;
  recaptchaAction?: string;
  turnstileRequired?: boolean;
  turnstileSkipped?: boolean;
  turnstileSiteKey?: string;
  captchaRequired?: boolean;
  captchaSiteKey?: string;
  captchaAction?: string;
  captchaLanguage?: string;
}

const SCRIPTS = {
  recaptcha: "https://www.google.com/recaptcha/api.js",
  turnstile: "https://challenges.cloudflare.com/turnstile/v0/api.js",
};
const OWN_SCRIPT = {
  recaptcha: /\/\/(www\.)?(google\.com|recaptcha\.net)\/recaptcha\//,
  turnstile: /\/\/challenges\.cloudflare\.com\/turnstile\//,
};
const PASSED = "kodosiPersonPassed";
const FAILED = "kodosiPersonFailed";
const LAPSED = "kodosiPersonLapsed";
// After this, a form goes without the answer, and Keycloak decides.
const PATIENCE_MS = 8000;

const REFUSALS = [
  "recaptchaFailed",
  "recaptchaNotConfigured",
  "turnstileVerificationFailed",
  "turnstileMissingToken",
  "turnstileVerificationError",
  "turnstileIpBlocked",
] as const;

/** Scripts that put a widget into Keycloak's own pages. Ours has a place for it. */
export function isInjection(src: string): boolean {
  return /\/turnstile-injector\.js([?#]|$)/.test(src) || /\/config\.js\?(.*&)?siteKey=/.test(src);
}

function configOf(kcContext: KcContext): Config | null {
  const given = kcContext as Given;
  if (given.recaptchaRequired && given.recaptchaSiteKey)
    return {
      service: "recaptcha",
      siteKey: given.recaptchaSiteKey,
      action: given.recaptchaAction,
      widget: !!given.recaptchaVisible || given.recaptchaAction === undefined,
    };
  if (given.turnstileRequired && !given.turnstileSkipped && given.turnstileSiteKey)
    return { service: "turnstile", siteKey: given.turnstileSiteKey, widget: true };
  if (given.captchaRequired && given.captchaSiteKey)
    return {
      service: "turnstile",
      siteKey: given.captchaSiteKey,
      action: given.captchaAction,
      language: given.captchaLanguage,
      widget: true,
    };
  for (const src of kcContext.scripts?.filter(isInjection) ?? []) {
    const siteKey = new URL(src, location.href).searchParams.get("siteKey");
    if (siteKey) return { service: "turnstile", siteKey, widget: true };
  }
  return null;
}

export type PersonCheck = ReturnType<typeof usePersonCheck>;

/**
 * The check that a person sends the form. A form that is sent earlier is held until the answer is
 * there. With `atOnce`, the form goes by itself then.
 */
export function usePersonCheck(kcContext: KcContext, form: string, { atOnce = false } = {}) {
  const { message, scripts } = kcContext;
  const [config] = useState(() => configOf(kcContext));
  const service = config?.service;
  const [phase, setPhase] = useState<"open" | "held" | "passed" | "failed">(
    config?.widget ? "open" : "passed",
  );
  const refused =
    message?.type === "error" && REFUSALS.some((key) => isMessage(message.summary, key));
  const [retried, setRetried] = useState(false);
  const stopped = refused && !retried;

  const send = useEffectEvent(() => {
    (document.getElementById(form) as HTMLFormElement | null)?.requestSubmit();
  });
  const pass = useEffectEvent(() => {
    const goes = phase === "held" || (atOnce && !stopped);
    // The form asks `hold` again when it goes, so the answer must be known before.
    flushSync(() => setPhase("passed"));
    if (goes) send();
  });

  useEffect(() => {
    if (phase !== "held") return;
    const timer = window.setTimeout(() => pass(), PATIENCE_MS);
    return () => clearTimeout(timer);
  }, [phase]);

  useEffect(() => {
    if (!service) return;
    const names = {
      [PASSED]: () => pass(),
      [FAILED]: () => setPhase("failed"),
      [LAPSED]: () => setPhase("open"),
      onSubmitRecaptcha: () => send(),
    };
    Object.assign(window, names);
    const own = OWN_SCRIPT[service];
    const listening = new AbortController();
    const blocked = ({ target }: Event) => {
      if (target instanceof HTMLScriptElement && own.test(target.src)) pass();
    };
    window.addEventListener("error", blocked, { capture: true, signal: listening.signal });
    const patience = window.setTimeout(() => {
      if (!widget()) pass();
    }, PATIENCE_MS);
    const script = document.createElement("script");
    script.src = SCRIPTS[service];
    script.async = true;
    if (!scripts?.some((src) => own.test(src))) document.head.appendChild(script);
    return () => {
      listening.abort();
      clearTimeout(patience);
      script.remove();
    };
  }, [service, scripts]);

  return {
    config,
    waits: phase === "held" || (atOnce && phase === "open"),
    refused,
    /** Keycloak refused the last answer, and the person has not asked for a new check. */
    stopped,
    problem:
      phase === "failed"
        ? say("turnstileVerificationFailed")
        : stopped
          ? message.summary
          : undefined,
    /** Holds the form back until the answer is there. */
    hold: (event: SubmitEvent) => {
      if (phase === "passed") return;
      event.preventDefault();
      if (phase === "failed") widget()?.reset();
      setPhase("held");
    },
    release: () => setPhase((now) => (now === "held" ? "open" : now)),
    retry: () => {
      setRetried(true);
      setPhase((now) => (now === "held" ? now : "open"));
      widget()?.reset();
    },
  };
}

function widget(): { reset(): void } | undefined {
  const { turnstile, grecaptcha } = window as unknown as Record<string, { reset(): void }>;
  return turnstile ?? grecaptcha;
}

/** A check without a box runs when this button is pressed. */
export function askOnPress({ config }: PersonCheck) {
  if (!config || config.widget) return {};
  return {
    "data-sitekey": config.siteKey,
    "data-callback": "onSubmitRecaptcha",
    "data-action": config.action,
    className: "g-recaptcha",
  };
}

export function PersonCheckRow({ check }: { check: PersonCheck }) {
  const { config, problem } = check;
  const box = useRef<HTMLDivElement>(null);
  const [shown, setShown] = useState(false);
  const [look] = useState(() => ({
    theme: matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light",
    small: matchMedia("(max-width: 380px)").matches,
  }));

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const watch = new ResizeObserver(() => setShown(el.offsetHeight > 8));
    watch.observe(el);
    return () => watch.disconnect();
  }, []);

  if (!config?.widget) return null;
  const turnstile = config.service === "turnstile";
  return (
    <fieldset
      aria-label={say("kdsPersonCheckLead")}
      className={cn("min-w-0", (shown || problem) && rule)}
    >
      <div className={cn(shown && "flex justify-center px-3 py-3")}>
        <div
          ref={box}
          className={cn(
            "max-w-full overflow-hidden rounded-md",
            turnstile && !look.small && "w-full",
          )}
        >
          <div
            className={turnstile ? "cf-turnstile" : "g-recaptcha"}
            data-sitekey={config.siteKey}
            data-action={config.action}
            data-language={config.language}
            data-theme={look.theme}
            data-size={look.small ? "compact" : turnstile ? "flexible" : "normal"}
            data-appearance={turnstile ? "interaction-only" : undefined}
            data-callback={PASSED}
            data-expired-callback={LAPSED}
            data-error-callback={FAILED}
          />
        </div>
      </div>
      {problem && (
        <div
          role="alert"
          className="resolve flex min-h-12 items-center gap-2.5 py-1.5 pr-2.5 pl-[18px]"
        >
          <TriangleExclamationPoint className="size-4 shrink-0 text-caution" strokeWidth={2.2} />
          <span className="min-w-0 flex-1 text-footnote text-ink">{problem}</span>
          <RowAction onClick={check.retry}>
            <span className="inline-flex items-center gap-1.5">
              <RotateCw className="size-3.5" strokeWidth={2.4} />
              {say("kdsTryAgain")}
            </span>
          </RowAction>
        </div>
      )}
    </fieldset>
  );
}
