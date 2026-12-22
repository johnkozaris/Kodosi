import type { PasswordPolicies } from "keycloakify/login/KcContext";

import { cn } from "../../parts/cn";
import { say } from "../i18n";

interface Rule {
  text: string;
  met: boolean;
  not?: boolean;
}

function rules(
  policies: PasswordPolicies,
  password: string,
  person: { username?: string | undefined; email?: string | undefined },
): Rule[] {
  const found: Rule[] = [];
  if (policies.length)
    found.push({
      text: say("kdsPolicyLength", `${policies.length}`),
      met: password.length >= policies.length,
    });
  if (policies.maxLength)
    found.push({
      text: say("kdsPolicyMax", `${policies.maxLength}`),
      met: password.length <= policies.maxLength,
      not: true,
    });
  if (policies.notUsername && person.username)
    found.push({
      text: say("kdsPolicyNotUsername"),
      met: password.toLowerCase() !== person.username.toLowerCase(),
      not: true,
    });
  if (policies.notEmail && person.email)
    found.push({
      text: say("kdsPolicyNotEmail"),
      met: password.toLowerCase() !== person.email.trim().toLowerCase(),
      not: true,
    });
  return found;
}

export function meetsPolicy(
  policies: PasswordPolicies | undefined,
  password: string,
  person: { username?: string | undefined; email?: string | undefined } = {},
): boolean {
  return !policies || rules(policies, password, person).every((rule) => rule.met);
}

export function PolicyTags({
  policies,
  password,
  username,
  email,
}: {
  policies: PasswordPolicies | undefined;
  password: string;
  username?: string | undefined;
  email?: string | undefined;
}) {
  const found = (policies ? rules(policies, password, { username, email }) : []).filter(
    (rule) => !rule.not || (password && !rule.met),
  );
  if (!found.length) return null;
  return (
    <ul className="flex flex-wrap gap-1.5 px-[18px] pt-1 pb-3.5">
      {found.map(({ text, met, not }) => (
        <li
          key={text}
          className={cn(
            "rounded-full px-2.5 py-[3px] text-caption font-medium transition-colors duration-200",
            not
              ? "pop bg-danger-soft text-danger"
              : password && met
                ? "bg-ready-soft text-ready"
                : "bg-well text-ink-muted",
          )}
        >
          {text}
          {password && met && !not && <span className="sr-only">, {say("kdsDone")}</span>}
        </li>
      ))}
    </ul>
  );
}
