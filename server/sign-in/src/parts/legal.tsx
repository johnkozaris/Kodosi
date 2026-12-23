import { Fragment } from "react";

import type { KcEnvName } from "../kc.gen";
import { say } from "../login/i18n";
import { QuietLink } from "./text";

export function Legal({ properties }: { properties: Record<KcEnvName, string> }) {
  const links = [
    { label: say("kdsTerms"), href: properties.KODOSI_TERMS_URL },
    { label: say("kdsPrivacy"), href: properties.KODOSI_PRIVACY_URL },
  ].filter(({ href }) => /^https?:\/\//i.test(href ?? ""));
  if (links.length === 0) return null;
  return (
    <p className="text-footnote text-ink-faint">
      {links.map(({ label, href }, i) => (
        <Fragment key={href}>
          {i > 0 && (
            <span aria-hidden className="mx-1.5">
              ·
            </span>
          )}
          <QuietLink
            href={href}
            target="_blank"
            rel="noreferrer"
            className="font-normal text-ink-muted hover:text-ink"
          >
            {label}
          </QuietLink>
        </Fragment>
      ))}
    </p>
  );
}
