import { useState } from "react";

import { say } from "../login/i18n";
import { cn } from "./cn";
import { option, Pill } from "./pill";

export interface Language {
  tag: string;
  label: string;
  href?: string;
}

/** A language is a link, or `onChoose` changes it and refuses with an error. */
export function Languages({
  languages,
  current,
  onChoose,
}: {
  languages: Language[];
  current: string;
  onChoose?: (tag: string) => Promise<unknown>;
}) {
  const [chosen, setChosen] = useState(current);
  if (languages.length < 2) return null;
  const sorted = languages.toSorted((a, b) => (a.tag < b.tag ? -1 : 1));
  const many = sorted.length > 5;
  return (
    <nav aria-label={say("kdsLanguage")} className="max-w-full">
      <Pill>
        {sorted.map(({ tag, label: name, href }) => {
          const on = tag === chosen;
          const shared = {
            lang: tag,
            "data-on": on ? "" : undefined,
            "aria-current": on ? ("true" as const) : undefined,
            "aria-label": name,
            title: name,
            className: cn(option(on), many && "px-2"),
          };
          const choose = () => {
            if (onChoose && chosen !== current) return;
            setChosen(tag);
            if (!on) onChoose?.(tag).catch(() => setChosen(current));
          };
          const short = (tag.split("-")[0] ?? tag).toUpperCase();
          return href ? (
            <a key={tag} href={href} hrefLang={tag} onClick={choose} {...shared}>
              {on && !many ? name : short}
            </a>
          ) : (
            <button key={tag} type="button" onClick={choose} {...shared}>
              {on && !many ? name : short}
            </button>
          );
        })}
      </Pill>
    </nav>
  );
}
