import { Check, ChevronRight } from "lucide-react";
import { useId } from "react";

import { fieldLabel } from "../../login/i18n";
import { cn } from "../../parts/cn";
import { composingKey, rule } from "../../parts/rows";
import type { Field } from "../keycloak";
import type { Profile } from "../profile";
import { named, say } from "../words";
import { type Act, Group } from "./group";

const FILLS: Record<string, string> = {
  firstName: "given-name",
  lastName: "family-name",
  email: "email",
};

function DetailRow({
  field: { name, displayName, required },
  profile,
  noteId,
}: {
  field: Field;
  profile: Profile;
  noteId: string;
}) {
  const id = useId();
  const refused = !!profile.refusal?.fields.includes(name);
  return (
    <div className={cn(rule, "flex min-h-[52px] items-center gap-3 py-2 pr-3 pl-[18px]")}>
      <label
        htmlFor={id}
        className={cn("shrink-0 text-[14.5px] sm:w-32", refused ? "text-danger" : "text-ink")}
      >
        {fieldLabel(name) ?? named(displayName || name)}
      </label>
      <div className="flex min-w-0 flex-1 items-center justify-end gap-2">
        {profile.saved.includes(name) && (
          <output className="pop flex shrink-0 items-center gap-1 text-caption font-medium text-ready">
            <Check className="size-3.5" strokeWidth={2.6} />
            {say("saved")}
          </output>
        )}
        {profile.refusal && name in profile.unsaved && (
          <span className="shrink-0 text-caption font-medium text-danger">{say("notSaved")}</span>
        )}
        <input
          id={id}
          type={name === "email" ? "email" : "text"}
          value={profile.shown(name)}
          required={required}
          aria-invalid={refused || undefined}
          aria-describedby={refused ? noteId : undefined}
          autoComplete={FILLS[name] ?? "off"}
          autoCapitalize={name === "username" || name === "email" ? "none" : undefined}
          spellCheck={false}
          onChange={(event) => profile.write(name, event.target.value)}
          onBlur={() => {
            if (document.hasFocus()) void profile.leave(name);
          }}
          onKeyDown={(event) => {
            if (composingKey(event)) return;
            if (event.key === "Enter") event.currentTarget.blur();
            if (event.key === "Escape") profile.takeBack(name);
          }}
          className="h-9 w-full min-w-0 rounded-md bg-transparent px-2.5 text-right font-mono text-[14px] text-ink-muted outline-none transition-[background-color,box-shadow,color] duration-200 hover:bg-well/60 focus:bg-well focus:text-left focus:text-ink focus:shadow-[var(--e-well),0_0_0_2px_color-mix(in_srgb,var(--accent)_55%,transparent)] sm:max-w-[290px] pointer-coarse:h-11 pointer-coarse:text-[16px]"
        />
      </div>
    </div>
  );
}

export function Details({ profile, act, order }: { profile: Profile; act: Act; order: number }) {
  const { person, fields, refusal } = profile;
  const noteId = useId();
  // With this, Keycloak wants a code before it takes another email.
  const asksForCode = person.userProfileMetadata?.attributes.some(
    ({ name, readOnly, annotations }) =>
      name === "email" && readOnly && annotations?.["kc.required.action.supported"],
  );
  if (!fields.length && !asksForCode) return null;
  return (
    <Group title={say("details")} order={order} note={refusal?.text} noteId={noteId}>
      {fields.map((field) => (
        <DetailRow key={field.name} field={field} profile={profile} noteId={noteId} />
      ))}
      {asksForCode && (
        <button
          type="button"
          onClick={() => act("UPDATE_EMAIL")}
          className={cn(
            rule,
            "group flex min-h-[52px] w-full items-center gap-3 py-2 pr-4 pl-[18px] text-left transition-colors duration-200 hover:bg-lifted focus-visible:-outline-offset-2 focus-visible:first:rounded-t-[20px] focus-visible:last:rounded-b-[20px]",
          )}
        >
          <span className="shrink-0 text-[14.5px] text-ink sm:w-32">{say("kdsEmail")}</span>
          <span className="min-w-0 flex-1 truncate text-right font-mono text-[14px] text-ink-muted">
            {person.email}
          </span>
          <ChevronRight className="size-4 shrink-0 text-ink-faint transition-transform duration-200 ease-out group-hover:translate-x-0.5" />
        </button>
      )}
    </Group>
  );
}
