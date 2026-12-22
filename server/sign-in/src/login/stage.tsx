import { useInsertScriptTags } from "keycloakify/tools/useInsertScriptTags";
import { TriangleExclamationPoint, X } from "lucide-react";
import {
  createContext,
  type ReactNode,
  type SubmitEvent,
  type SyntheticEvent,
  use,
  useEffect,
  useRef,
  useState,
} from "react";

import { useBanner } from "../frame/banner";
import { carried } from "../frame/carry";
import { useLeaving } from "../frame/leave";
import { Page } from "../frame/page";
import { Shell } from "../frame/shell";
import { cn } from "../parts/cn";
import { Languages } from "../parts/languages";
import { Legal } from "../parts/legal";
import { Avatar } from "../parts/person";
import { Note, QuietButton } from "../parts/text";
import { isInjection, type PersonCheck } from "./captcha";
import { i18n, say } from "./i18n";
import type { KcContext } from "./KcContext";

/** What Keycloak sent for this page. */
export const Here = createContext({} as KcContext);

function Sign({ form }: { form: "done" | "failed" }) {
  if (form === "failed")
    return (
      <TriangleExclamationPoint
        className="pop mr-2.5 inline-block size-[21px] align-[-3px] text-caution"
        strokeWidth={2.2}
      />
    );
  return (
    <svg viewBox="0 0 24 24" className="mr-2 inline-block size-6 align-[-4px]" aria-hidden>
      <path className="check-draw" pathLength={1} strokeWidth={3} d="M4.6 12.8l5 4.8 9.8-10.8" />
    </svg>
  );
}

function IdentityRow({ name, restart }: { name: string; restart: string }) {
  return (
    <div className="relative flex h-12 items-center gap-2.5 pr-2.5 pl-4 after:absolute after:right-0 after:bottom-0 after:left-[54px] after:h-px after:bg-hairline/60">
      <Avatar name={name} size={28} />
      <input
        readOnly
        tabIndex={-1}
        aria-label={name}
        value={name}
        autoComplete="username"
        className="min-w-0 flex-1 truncate bg-transparent font-mono text-[14px] text-ink-muted outline-none pointer-coarse:text-[16px]"
      />
      <a
        href={restart}
        id="reset-login"
        aria-label={say("kdsNotYou")}
        title={say("kdsNotYou")}
        className="grid size-8 shrink-0 place-items-center rounded-full text-ink-muted transition-colors duration-200 hover:bg-well/70 hover:text-ink focus-visible:-outline-offset-2 pointer-coarse:size-11"
      >
        <X className="size-[15px]" strokeWidth={2.2} />
      </a>
    </div>
  );
}

function useScripts({ scripts, url, authenticationSession }: KcContext) {
  const { insertScriptTags } = useInsertScriptTags({
    componentOrHookName: "Stage",
    scriptTags: [
      ...(scripts ?? [])
        .filter((src) => !isInjection(src))
        .map((src) => ({ type: "text/javascript" as const, src })),
      {
        type: "module",
        textContent: [
          `import { startSessionPolling, checkAuthSession } from ${JSON.stringify(`${url.resourcesPath}/js/authChecker.js`)};`,
          `startSessionPolling(${JSON.stringify(url.ssoLoginInOtherTabsUrl)});`,
          authenticationSession
            ? `checkAuthSession(${JSON.stringify(authenticationSession.authSessionIdHash)});`
            : "",
        ].join("\n"),
      },
    ],
  });
  useEffect(insertScriptTags, [insertScriptTags]);
}

/** The frame of a sign-in page: title, card, what went wrong, and the ways on. */
export function Stage({
  tab,
  title,
  lead,
  sign,
  banner = false,
  problem,
  attempt = 0,
  check,
  quiet,
  warns,
  wide,
  below,
  foot,
  children,
}: {
  /** The name of the page, when its title is more than text. */
  tab?: string | undefined;
  title: ReactNode;
  lead?: ReactNode;
  sign?: "done" | "failed" | undefined;
  banner?: boolean;
  /** What the page itself has to say about a field, in the place of Keycloak's message. */
  problem?: string | undefined;
  attempt?: number | undefined;
  /** The page has a person check, which says its own refusals. */
  check?: PersonCheck;
  /** The page says Keycloak's message in its own way. */
  quiet?: boolean | undefined;
  /** Show Keycloak's warnings. Our titles say already what they ask for. */
  warns?: boolean;
  wide?: boolean;
  below?: ReactNode;
  foot?: ReactNode;
  children?: ReactNode;
}) {
  const kcContext = use(Here);
  const { url, message, auth, properties } = kcContext;
  const shell = useRef<HTMLDivElement>(null);
  const name = tab ?? (typeof title === "string" ? title : say("kdsSignIn"));
  const waits = !!check?.waits;
  const [leaving, setLeaving] = useLeaving({ shell, title: name, waits });
  useBanner(banner);
  useScripts(kcContext);

  const before = carried()?.title;
  const continues = carried() !== null;
  const [roll, setRoll] = useState({
    name,
    out: before && before !== name ? before : undefined,
    turn: 0,
  });
  if (roll.name !== name) setRoll({ name, out: roll.name, turn: roll.turn + 1 });

  const said =
    quiet || problem || check?.refused || (message?.type === "warning" && !warns)
      ? undefined
      : message;
  const refusal =
    problem || check?.stopped || said?.type === "error"
      ? `${attempt}:${problem || said?.summary || ""}`
      : undefined;
  // Typing answers a refusal: it leaves until the next one.
  const [answered, setAnswered] = useState<string>();
  const refused = refusal !== undefined && answered !== refusal;

  const typed = (event: SyntheticEvent) => {
    if (event.target instanceof HTMLInputElement) setAnswered(refusal);
  };
  const blockRepeat = (event: SubmitEvent) => {
    if (!leaving) return;
    event.preventDefault();
    event.stopPropagation();
  };
  const submit = (event: SubmitEvent) => {
    if (!event.defaultPrevented) setLeaving(true);
  };

  return (
    <Page
      wide={wide}
      banner={banner}
      onInput={typed}
      onSubmitCapture={blockRepeat}
      onSubmit={submit}
      foot={
        foot ?? (
          <>
            <Languages
              current={i18n.currentLanguage.languageTag}
              languages={i18n.enabledLanguages.map(({ languageTag, label, href }) => ({
                tag: languageTag,
                label,
                href,
              }))}
            />
            <Legal properties={properties} />
          </>
        )
      }
    >
      <title>{`${name} · Kodosi`}</title>
      <div className={cn("w-full text-center", banner ? "mt-9" : "mt-8")}>
        <h1 className="roll font-mono text-title font-medium text-ink">
          {roll.out && (
            <span key={`out-${roll.turn}`} aria-hidden className="roll-out">
              {roll.out}
            </span>
          )}
          <span key={`in-${roll.turn}`} className={roll.out && "roll-in"}>
            {sign && <Sign form={sign} />}
            {title}
          </span>
        </h1>
        {lead && (
          <div
            key={`lead-${roll.turn}`}
            className={cn(
              "mx-auto mt-2.5 max-w-[40ch] text-callout text-balance text-ink-muted",
              (continues || roll.turn > 0) && "resolve",
            )}
          >
            {lead}
          </div>
        )}
      </div>
      {children && (
        <div className="mt-7 w-full">
          <Shell ref={shell} busy={leaving} waits={waits} wrong={refused ? refusal : undefined}>
            {auth?.showUsername && !auth.showResetCredentials && auth.attemptedUsername && (
              <IdentityRow name={auth.attemptedUsername} restart={url.loginRestartFlowUrl} />
            )}
            {children}
          </Shell>
        </div>
      )}
      <div aria-live="polite" className="w-full">
        {refused && problem ? (
          <Note text={problem} />
        ) : (
          said && <Note type={said.type} text={said.summary} />
        )}
      </div>
      {(below || auth?.showTryAnotherWayLink) && (
        <div
          className={cn("mt-5 flex w-full flex-col items-center gap-2.5", continues && "resolve")}
        >
          {below}
          {auth?.showTryAnotherWayLink && (
            <form action={url.loginAction} method="post">
              <input type="hidden" name="tryAnotherWay" value="on" />
              <QuietButton type="submit">{say("kdsAnotherWay")}</QuietButton>
            </form>
          )}
        </div>
      )}
    </Page>
  );
}
