import type { Attribute } from "keycloakify/login/KcContext";
import { BadgeCheck } from "lucide-react";
import { type KeyboardEvent, lazy, type ReactNode, useRef, useState } from "react";
import { flushSync } from "react-dom";

import { WideButton } from "../../parts/button";
import { cn } from "../../parts/cn";
import { Avatar } from "../../parts/person";
import { composingKey, Go, rule, SignOutOthers, TextRow } from "../../parts/rows";
import { CancelAction, QuietButton, QuietLink } from "../../parts/text";
import { askOnPress, PersonCheckRow, usePersonCheck } from "../captcha";
import { fieldLabel, say, sayKey, sayLength } from "../i18n";
import type { Page } from "../KcContext";
import { NewPassword } from "../new-password";
import { Stage } from "../stage";
import { AcceptTerms } from "./terms";

const Other = lazy(() => import("./other"));

type Joins = Page<
  "register.ftl" | "login-update-profile.ftl" | "idp-review-user-profile.ftl" | "update-email.ftl"
>;
type StepId = "handle" | "details" | "password";

const FORMS = {
  "register.ftl": {
    form: "kc-register-form",
    title: "kdsDetailsTitle",
    finish: "kdsMakeAccount",
  },
  "login-update-profile.ftl": {
    form: "kc-update-profile-form",
    title: "requiredAction.UPDATE_PROFILE",
    finish: "kdsSave",
  },
  "idp-review-user-profile.ftl": {
    form: "kc-idp-review-profile-form",
    title: "requiredAction.UPDATE_PROFILE",
    finish: "kdsContinue",
  },
  "update-email.ftl": {
    form: "kc-update-email-form",
    title: "requiredAction.UPDATE_EMAIL",
    finish: "kdsSave",
  },
} as const;

const PLAIN = new Set([undefined, "text", "html5-email", "html5-tel", "html5-url"]);

function isPlain({ multivalued, annotations }: Attribute): boolean {
  return (
    !multivalued && !annotations.inputOptionsFromValidation && PLAIN.has(annotations.inputType)
  );
}

function breaksPattern({ validators }: Attribute, typed: string): boolean {
  const pattern = validators.pattern?.pattern;
  if (!pattern || !typed) return false;
  try {
    return !new RegExp(pattern).test(typed);
  } catch {
    return false;
  }
}

function patternWords({ validators }: Attribute): string {
  const words = validators.pattern?.["error-message"];
  return words ? sayKey(words) : say("error-person-name-invalid-character");
}

function problemOf(attribute: Attribute, value: string): string | null {
  const typed = value.trim();
  if (!typed) return attribute.required ? say("kdsFill") : null;
  const { length, email } = attribute.validators;
  if ((email || attribute.name === "email") && !/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(typed))
    return say("invalidEmailMessage");
  if (breaksPattern(attribute, typed)) return patternWords(attribute);
  const min = Number(length?.min ?? 0);
  const max = Number(length?.max ?? 0);
  return typed.length < min || (max > 0 && typed.length > max) ? sayLength(min, max) : null;
}

function PersonChip({
  name,
  handle,
  onPress,
}: {
  name: string;
  handle: string;
  onPress: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onPress}
      aria-label={`${say("kdsBack")}: ${[name, handle && `@${handle}`].filter(Boolean).join(", ")}`}
      className="sheet rise inline-flex h-10 max-w-full items-center gap-2.5 rounded-full pr-4 pl-1.5 text-footnote transition-[background-color,scale] duration-200 hover:bg-lifted active:scale-[0.97]"
    >
      <Avatar name={name || handle} size={28} />
      {name && <span className="truncate font-medium text-ink">{name}</span>}
      {handle && <span className="truncate font-mono text-ink-muted">@{handle}</span>}
    </button>
  );
}

/** The pages that ask who a person is. Fields that our rows cannot show go to Keycloakify's page. */
export function Joining(kcContext: Joins) {
  const attributes = Object.values(kcContext.profile.attributesByName);
  if (!attributes.every(isPlain)) return <Other {...kcContext} />;
  return <Steps kcContext={kcContext} attributes={attributes} />;
}

function Steps({ kcContext, attributes }: { kcContext: Joins; attributes: Attribute[] }) {
  const { url, message, messagesPerField, isAppInitiatedAction } = kcContext;
  const { form, title, finish } = FORMS[kcContext.pageId];
  const joins = kcContext.pageId === "register.ftl" ? kcContext : undefined;
  const confirmed = joins?.kodosiEmail;
  const username = attributes.find((one) => one.name === "username" && !one.readOnly);
  const language = attributes.find((one) => one.name === "locale");
  const details = attributes.filter((one) => one !== username && one !== language);
  const steps: StepId[] = [];
  if (username) steps.push("handle");
  if (details.length) steps.push("details");
  if (joins?.passwordRequired) steps.push("password");
  const first = steps[0] as StepId;
  const last = steps.at(-1) as StepId;

  const [values, setValues] = useState<Record<string, string>>(() => ({
    ...Object.fromEntries(attributes.map(({ name, value }) => [name, value ?? ""])),
    ...(confirmed && { email: confirmed }),
  }));
  const [password, setPassword] = useState("");
  const [accepted, setAccepted] = useState(false);

  const refused = [
    ...attributes.map(({ name }) => name),
    "password",
    "password-confirm",
    "termsAccepted",
  ].find((name) => messagesPerField.existsError(name));
  const [found, setFound] = useState(
    refused
      ? {
          field: refused === "password-confirm" ? "password" : refused,
          text: messagesPerField.get(refused),
          attempt: 0,
        }
      : undefined,
  );
  const [step, setStep] = useState<StepId>(() => {
    if (refused && refused in values) return refused === username?.name ? "handle" : "details";
    return refused || message?.type === "error" ? last : first;
  });
  const body = useRef<HTMLFormElement>(null);
  const check = usePersonCheck(kcContext, form);

  const go = (to: StepId | undefined) => {
    if (!to) return;
    check.release();
    setFound(undefined);
    flushSync(() => setStep(to));
    const open = "input:not([type=hidden],[type=checkbox],[readonly])";
    body.current?.querySelector<HTMLInputElement>(`[data-step="${to}"] ${open}`)?.focus();
  };
  const refuse = (field: string, text: string) => {
    setFound((before) => ({ field, text, attempt: before ? before.attempt + 1 : 1 }));
    body.current?.querySelector<HTMLInputElement>(`[name="${CSS.escape(field)}"]`)?.focus();
    return false;
  };
  const sound = (): boolean => {
    const asked = step === "details" ? details : step === "handle" && username ? [username] : [];
    for (const attribute of asked) {
      const text = problemOf(attribute, values[attribute.name] ?? "");
      if (text) return refuse(attribute.name, text);
    }
    if (step === "password" && !password) return refuse("password", say("kdsFill"));
    if (step === last && joins?.termsAcceptanceRequired && !accepted)
      return refuse("termsAccepted", say("termsAcceptanceRequired"));
    return true;
  };
  const next = () => {
    if (sound()) go(steps[steps.indexOf(step) + 1]);
  };
  const enter = (event: KeyboardEvent) => {
    if (event.key !== "Enter" || step === last || composingKey(event)) return;
    event.preventDefault();
    next();
  };
  const change = (name: string, value: string) => setValues((now) => ({ ...now, [name]: value }));

  const handle = values.username ?? "";
  const name = [values.firstName, values.lastName].filter((part) => part?.trim()).join(" ");
  const invalid = (field: string) => found?.field === field;

  const finishing = (
    <>
      {joins?.termsAcceptanceRequired && (
        <AcceptTerms
          accepted={accepted}
          onChange={setAccepted}
          invalid={invalid("termsAccepted")}
        />
      )}
      <PersonCheckRow check={check} />
      <div className={cn(rule, "p-3")}>
        <WideButton {...askOnPress(check)}>{say(finish)}</WideButton>
      </div>
    </>
  );

  return (
    <Stage
      title={say(
        step === "handle"
          ? "kdsHandleTitle"
          : step === "details"
            ? title
            : "requiredAction.UPDATE_PASSWORD",
      )}
      lead={
        step === "handle"
          ? say("kdsHandleLead")
          : (name || handle) && <PersonChip name={name} handle={handle} onPress={() => go(first)} />
      }
      problem={found?.text}
      attempt={found?.attempt}
      quiet={!!refused}
      check={check}
      below={
        <>
          {step !== first && (
            <QuietButton onClick={() => go(steps[steps.indexOf(step) - 1])}>
              {say("kdsBack")}
            </QuietButton>
          )}
          {joins && <QuietLink href={joins.url.loginUrl}>{say("kdsHaveAccount")}</QuietLink>}
          {isAppInitiatedAction && <CancelAction form={form} />}
        </>
      }
    >
      <form
        ref={body}
        id={form}
        action={joins ? joins.url.registrationAction : url.loginAction}
        method="post"
        noValidate
        onSubmit={(event) => {
          if (event.submitter?.getAttribute("name") === "cancel-aia") return;
          if (step !== last) {
            event.preventDefault();
            next();
          } else if (sound()) check.hold(event);
          else event.preventDefault();
        }}
      >
        {username && (
          <HandleStep
            attribute={username}
            value={handle}
            shown={step === "handle"}
            invalid={invalid("username")}
            onChange={(value) => change("username", value)}
            onKeyDown={enter}
            onNext={last === "handle" ? undefined : next}
          >
            {last === "handle" && finishing}
          </HandleStep>
        )}
        {details.length > 0 && (
          <DetailsStep
            attributes={details}
            values={values}
            confirmed={confirmed}
            shown={step === "details"}
            invalid={invalid}
            onChange={change}
            onKeyDown={enter}
            onNext={last === "details" ? undefined : next}
          >
            {kcContext.pageId === "update-email.ftl" && <SignOutOthers shown />}
            {last === "details" && finishing}
          </DetailsStep>
        )}
        {language && (
          <input
            type="hidden"
            name="locale"
            value={kcContext.locale?.currentLanguageTag ?? language.value ?? ""}
          />
        )}
        {joins?.passwordRequired && (
          <div data-step="password" className={step === "password" ? "resolve" : "hidden"}>
            <NewPassword
              name="password"
              label={say("kdsPassword")}
              value={password}
              onChange={setPassword}
              policies={joins.passwordPolicies}
              person={{ username: handle, email: values.email }}
              invalid={invalid("password")}
              autoFocus={step === "password"}
            />
            {finishing}
          </div>
        )}
      </form>
    </Stage>
  );
}

/** What the steps before the last one share. Without `onNext` the step is the last one. */
type StepParts = {
  shown: boolean;
  onKeyDown: (event: KeyboardEvent) => void;
  onNext: (() => void) | undefined;
  children: ReactNode;
};

function HandleStep({
  attribute,
  value,
  shown,
  invalid,
  onChange,
  onKeyDown,
  onNext,
  children,
}: StepParts & {
  attribute: Attribute;
  value: string;
  invalid: boolean;
  onChange: (value: string) => void;
}) {
  const breaks = breaksPattern(attribute, value);
  // Once the page refused the name, it says the rule below the card.
  const warns = breaks && !invalid;
  const { length } = attribute.validators;
  return (
    <div data-step="handle" className={shown ? "resolve" : "hidden"}>
      <div className="flex items-center gap-3 py-4 pr-2.5 pl-4">
        <Avatar name={value} size={44} />
        <label className="flex min-w-0 flex-1 items-baseline gap-px">
          <span
            aria-hidden
            className="font-mono text-[21px] leading-[30px] font-medium text-ink-muted"
          >
            @
          </span>
          <input
            ref={(input) => input?.setCustomValidity(breaks ? patternWords(attribute) : "")}
            id="username"
            name="username"
            className="handle-input"
            aria-label={say("kdsUsername")}
            aria-invalid={invalid || breaks}
            aria-describedby={warns ? "handle-rule" : undefined}
            placeholder={say("kdsHandleSample")}
            value={value}
            onChange={(event) => onChange(event.target.value.replace(/^@+|\s+/g, "").toLowerCase())}
            onKeyDown={onKeyDown}
            autoFocus={shown}
            autoComplete="username"
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            required
            minLength={Number(length?.min ?? 0) || undefined}
            maxLength={Number(length?.max ?? 0) || undefined}
          />
        </label>
        {onNext && <Go type="button" label={say("kdsContinue")} onClick={onNext} />}
      </div>
      <div aria-live="polite">
        {warns && (
          <p
            id="handle-rule"
            className={cn(rule, "resolve px-[18px] py-2.5 text-footnote text-caution")}
          >
            {patternWords(attribute)}
          </p>
        )}
      </div>
      {children}
    </div>
  );
}

function DetailsStep({
  attributes,
  values,
  confirmed,
  shown,
  invalid,
  onChange,
  onKeyDown,
  onNext,
  children,
}: StepParts & {
  attributes: Attribute[];
  values: Record<string, string>;
  /** The address that the person proved with a code. */
  confirmed: string | undefined;
  invalid: (field: string) => boolean;
  onChange: (field: string, value: string) => void;
}) {
  const isConfirmed = ({ name }: Attribute) => name === "email" && !!confirmed;
  const first = attributes.findIndex((one) => !isConfirmed(one));
  return (
    <div data-step="details" className={shown ? "resolve" : "hidden"}>
      {attributes.map((attribute, i) => {
        const { name, required, annotations } = attribute;
        const fixed = isConfirmed(attribute);
        const readOnly = attribute.readOnly || fixed;
        const optional = !required && !readOnly && !values[name];
        const arrow = i === attributes.length - 1 ? onNext : undefined;
        return (
          <TextRow
            key={name}
            id={name}
            name={name}
            label={fieldLabel(name) ?? sayKey(attribute.displayName ?? name)}
            type={annotations.inputType?.replace("html5-", "") ?? "text"}
            value={values[name]}
            onChange={(event) => onChange(name, event.target.value)}
            onKeyDown={onKeyDown}
            readOnly={readOnly}
            tabIndex={fixed ? -1 : undefined}
            required={required}
            autoComplete={attribute.autocomplete}
            autoFocus={shown && i === first}
            invalid={invalid(name)}
            end={
              (fixed || optional || arrow) && (
                <>
                  {fixed && <BadgeCheck className="size-[18px] text-ready" />}
                  {optional && (
                    <span className="pr-2 text-caption text-ink-faint">{say("kdsOptional")}</span>
                  )}
                  {arrow && <Go type="button" label={say("kdsContinue")} onClick={arrow} />}
                </>
              )
            }
          />
        );
      })}
      {children}
    </div>
  );
}
