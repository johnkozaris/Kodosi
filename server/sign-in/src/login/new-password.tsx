import type { PasswordPolicies } from "keycloakify/login/KcContext";
import { type ReactNode, useEffect, useRef } from "react";

import { cn } from "../parts/cn";
import { PasswordRow } from "../parts/rows";
import { say } from "./i18n";

interface Person {
  username?: string | undefined;
  email?: string | undefined;
}

interface Rule {
  text: string;
  met: boolean;
  /** Something that the password must not be is only said when it is. */
  not?: boolean;
}

function rulesFor(policies: PasswordPolicies, password: string, person: Person): Rule[] {
  const isNot = (value: string | undefined) =>
    password.toLowerCase() !== value?.trim().toLowerCase();
  const rules: (Rule | false | undefined)[] = [
    !!policies.length && {
      text: say("kdsPolicyLength", policies.length),
      met: password.length >= policies.length,
    },
    !!policies.maxLength && {
      text: say("kdsPolicyMax", policies.maxLength),
      met: password.length <= policies.maxLength,
      not: true,
    },
    policies.notUsername &&
      !!person.username && {
        text: say("kdsPolicyNotUsername"),
        met: isNot(person.username),
        not: true,
      },
    policies.notEmail &&
      !!person.email && { text: say("kdsPolicyNotEmail"), met: isNot(person.email), not: true },
  ];
  return rules.filter((rule) => !!rule);
}

/** The field for a new password with the rules of the realm. Keycloak also wants it repeated. */
export function NewPassword({
  name,
  label,
  value,
  onChange,
  policies,
  person,
  invalid,
  autoFocus,
  end,
}: {
  name: string;
  label: string;
  /** What was typed, for the rules. The field keeps its text itself, so it is not in the page's markup. */
  value: string;
  onChange: (value: string) => void;
  policies: PasswordPolicies | undefined;
  person: Person;
  invalid: boolean;
  autoFocus: boolean;
  end?: ReactNode;
}) {
  const repeated = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const form = repeated.current?.form;
    const repeat = ({ formData }: FormDataEvent) =>
      formData.set("password-confirm", formData.get(name) ?? "");
    form?.addEventListener("formdata", repeat);
    return () => form?.removeEventListener("formdata", repeat);
  }, [name]);

  const rules = rulesFor(policies ?? {}, value, person);
  const said = rules.filter(({ not, met }) => !not || (value && !met));
  return (
    <>
      <PasswordRow
        id={name}
        name={name}
        label={label}
        autoComplete="new-password"
        autoFocus={autoFocus}
        required
        invalid={invalid}
        onChange={(event) => onChange(event.target.value)}
        fits={rules.every(({ met }) => met)}
        end={end}
      />
      <input ref={repeated} type="hidden" id="password-confirm" name="password-confirm" />
      {said.length > 0 && (
        <ul className="flex flex-wrap gap-1.5 px-[18px] pt-1 pb-3.5">
          {said.map(({ text, met, not }) => (
            <li
              key={text}
              className={cn(
                "rounded-full px-2.5 py-[3px] text-caption font-medium transition-colors duration-200",
                not
                  ? "pop bg-danger-soft text-danger"
                  : value && met
                    ? "bg-ready-soft text-ready"
                    : "bg-well text-ink-muted",
              )}
            >
              {text}
              {value && met && !not && <span className="sr-only">, {say("kdsDone")}</span>}
            </li>
          ))}
        </ul>
      )}
    </>
  );
}
