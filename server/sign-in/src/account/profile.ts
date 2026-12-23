import { useEffect, useRef, useState } from "react";

import { type Account, type Person, Refused } from "./keycloak";
import { sentence } from "./words";

type Values = Record<string, string>;

const OWN = ["username", "email", "firstName", "lastName"] as const;
const isOwn = (name: string): name is (typeof OWN)[number] =>
  (OWN as readonly string[]).includes(name);

function valueOf(person: Person, name: string): string {
  return (isOwn(name) ? person[name] : person.attributes?.[name]?.[0]) ?? "";
}

function withValues(person: Person, values: Values): Person {
  const next = { ...person, attributes: { ...person.attributes } };
  for (const [name, value] of Object.entries(values)) {
    if (isOwn(name)) next[name] = value;
    else next.attributes[name] = [value];
  }
  return next;
}

export type Profile = ReturnType<typeof useProfile>;

/**
 * The fields that a person can change. What is typed is a draft until its field is left. Keycloak
 * checks the whole profile, so every draft goes along, and saves run one after the other.
 */
export function useProfile(account: Account, loaded: Person = {}) {
  const [{ taken, drafts, refusal, saved }, setEdit] = useState<{
    /** What Keycloak took since the page opened. */
    taken: Values;
    drafts: Values;
    refusal?: { fields: string[]; text: string } | undefined;
    /** The fields that say for a moment that they are saved. */
    saved: string[];
  }>({ taken: {}, drafts: {}, saved: [] });
  /** The save that runs. The next one waits for it. */
  const running = useRef<Promise<void>>(undefined);

  useEffect(() => {
    if (!saved.length) return;
    const timer = window.setTimeout(() => setEdit((now) => ({ ...now, saved: [] })), 1600);
    return () => clearTimeout(timer);
  }, [saved]);

  const person = withValues(loaded, taken);
  const fields = (person.userProfileMetadata?.attributes ?? []).filter(
    ({ name, readOnly, multivalued }) => !readOnly && !multivalued && name !== "locale",
  );
  const unsaved = Object.fromEntries(
    Object.entries(drafts)
      .map(([name, typed]) => [name, typed.trim()] as const)
      .filter(([name, typed]) => typed !== valueOf(person, name).trim()),
  );

  const save = async (values: Values) => {
    const before = running.current;
    const mine = (async () => {
      await before?.catch(() => {});
      const newest = await account.call<Person>("/?userProfileMetadata=false");
      await account.call("/", "POST", withValues(newest, values));
    })();
    running.current = mine;
    try {
      await mine;
    } finally {
      if (running.current === mine) running.current = undefined;
    }
    setEdit((now) => ({
      taken: { ...now.taken, ...values },
      drafts: Object.fromEntries(
        Object.entries(now.drafts).filter(([name, typed]) => typed.trim() !== values[name]),
      ),
      saved: Object.keys(values),
    }));
  };

  const refusalOf = (error: unknown) => {
    const problems = error instanceof Refused ? error.problems : [];
    return {
      fields: fields
        .map(({ name }) => name)
        .filter((name) => problems.some(({ field }) => field === name)),
      text: sentence(error),
    };
  };

  return {
    person,
    fields,
    unsaved,
    refusal,
    saved,
    shown: (name: string) => drafts[name] ?? valueOf(person, name),
    write: (name: string, value: string) =>
      setEdit((now) => ({ ...now, drafts: { ...now.drafts, [name]: value } })),
    takeBack: (name: string) =>
      setEdit((now) => {
        const { [name]: _, ...others } = now.drafts;
        const answered = now.refusal?.fields.every((field) => field === name);
        return { ...now, drafts: others, refusal: answered ? undefined : now.refusal };
      }),
    leave: async (name: string) => {
      if (!Object.keys(unsaved).length)
        return setEdit((now) => ({ ...now, drafts: {}, refusal: undefined }));
      try {
        await save(unsaved);
      } catch (error) {
        const said = refusalOf(error);
        if (!said.fields.length) said.fields.push(name);
        // The person can have taken back what was refused.
        setEdit((now) =>
          Object.keys(unsaved).some((one) => one in now.drafts) ? { ...now, refusal: said } : now,
        );
      }
    },
    /** Ends with the save that runs, if there is one, and fails if Keycloak refuses it. */
    saving: () => running.current,
    /** Keycloak speaks the language of the profile. */
    chooseLanguage: async (tag: string) => {
      try {
        await save({ locale: tag });
        location.reload();
      } catch (error) {
        setEdit((now) => ({ ...now, refusal: refusalOf(error) }));
        throw error;
      }
    },
  };
}
