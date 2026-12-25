import { useEffect, useRef, useState, useTransition } from "react";

import { useLeaving } from "../frame/leave";
import { Page } from "../frame/page";
import { cn } from "../parts/cn";
import { Languages } from "../parts/languages";
import { Legal } from "../parts/legal";
import { Avatar } from "../parts/person";
import { QuietButton, QuietLink } from "../parts/text";
import { Apps } from "./groups/apps";
import { Details } from "./groups/details";
import { SignedIn } from "./groups/devices";
import { LinkedAccounts } from "./groups/linked";
import { SignIn } from "./groups/ways";
import type { KcContext } from "./KcContext";
import {
  type Account,
  Denied,
  type Device,
  type Linked,
  type Person,
  type Program,
  type Way,
} from "./keycloak";
import { useProfile } from "./profile";
import { named, say } from "./words";

/** A list that Keycloak may keep to itself. The page then shows none, and the rest of it opens. */
async function optional<T>(list: Promise<T[]>): Promise<T[]> {
  try {
    return await list;
  } catch (error) {
    if (error instanceof Denied) return [];
    throw error;
  }
}

async function gather({ call }: Account, kcContext: KcContext) {
  const [person, ways, devices, linked, programs] = await Promise.all([
    call<Person>("/?userProfileMetadata=true"),
    call<Way[]>("/credentials"),
    call<Device[]>("/sessions/devices"),
    kcContext.isLinkedAccountsEnabled ? optional(call<Linked[]>("/linked-accounts")) : [],
    kcContext.isViewApplicationsEnabled === false ? [] : optional(call<Program[]>("/applications")),
  ]);
  return { person, ways, devices, linked, programs };
}

const reload = () => location.reload();

const languageName = (tag: string) =>
  new Intl.DisplayNames([tag], { type: "language" }).of(tag) ?? tag;

export default function KcPage({ kcContext, account }: { kcContext: KcContext; account: Account }) {
  const { realm, referrer_uri } = kcContext;
  const first = useRef<HTMLDivElement>(null);
  const title = useRef<HTMLHeadingElement>(null);
  const [facts, setFacts] = useState<Awaited<ReturnType<typeof gather>>>();
  const [, load] = useTransition();
  // React takes an error in here to the boundary that says that the account did not open.
  useEffect(
    () => load(async () => setFacts(await gather(account, kcContext))),
    [account, kcContext],
  );
  const profile = useProfile(account, facts?.person);
  const [leaving, setLeaving] = useLeaving({ shell: first, waits: !facts, onReturn: reload });

  // A press takes the focus from a field, which saves it. The page stays until Keycloak has that.
  const leave = async (go: () => void) => {
    if (leaving) return;
    setLeaving(true);
    try {
      await profile.saving();
      go();
    } catch {
      setLeaving(false);
    }
  };
  const act = (action: string) => void leave(() => account.act(action));

  const { firstName, lastName, username, email } = profile.person;
  const fullName = [firstName?.trim(), lastName?.trim()].filter(Boolean).join(" ");
  const handle =
    !realm.registrationEmailAsUsername && username && username !== email && `@${username}`;
  const name = fullName || handle || email || "";
  const languages =
    facts && realm.isInternationalizationEnabled ? Object.keys(kcContext.supportedLocales) : [];

  return (
    <Page
      wide
      foot={
        <>
          <Languages
            current={kcContext.locale}
            languages={languages.map((tag) => ({ tag, label: languageName(tag) }))}
            onChoose={profile.chooseLanguage}
          />
          <Legal properties={kcContext.properties} />
        </>
      }
    >
      <title>{`${say("title")} · Kodosi`}</title>
      <div
        className={cn(
          "mt-8 flex w-full flex-col items-center text-center",
          facts ? "resolve" : "invisible",
        )}
      >
        <Avatar name={name} size={56} />
        <h1
          ref={title}
          tabIndex={-1}
          className="mt-3.5 max-w-full font-mono text-title font-medium text-balance wrap-break-word text-ink outline-none"
        >
          {name || " "}
        </h1>
        <p className="mt-1 max-w-full truncate font-mono text-footnote text-ink-muted">
          {(fullName && handle) || " "}
        </p>
      </div>
      <div className="mt-6 w-full">
        <SignIn
          shell={first}
          ways={facts?.ways}
          act={act}
          leaving={leaving}
          failed={account.failed}
        />
        {facts && (
          <>
            <LinkedAccounts account={account} linked={facts.linked} act={act} order={0} />
            <SignedIn
              account={account}
              devices={facts.devices}
              clientId={kcContext.clientId}
              order={1}
            />
            <Apps account={account} programs={facts.programs} home={title} order={1} />
            <Details profile={profile} act={act} order={2} />
            <div className="rise mt-9 flex flex-wrap items-center justify-center gap-x-6 gap-y-2 [animation-delay:210ms]">
              {referrer_uri && (
                <QuietLink
                  href={referrer_uri}
                  onClick={(event) => {
                    const link = event.currentTarget;
                    const saving = profile.saving();
                    if (!saving) return;
                    event.preventDefault();
                    saving.then(
                      () => link.click(),
                      () => {},
                    );
                  }}
                >
                  {say("kdsBackTo", named(kcContext.referrerName ?? "") || "Kodosi")}
                </QuietLink>
              )}
              <QuietButton onClick={() => void leave(account.signOut)}>
                {say("kdsSignOut")}
              </QuietButton>
            </div>
            {kcContext.deleteAccountAllowed && (
              <div className="rise mt-10 flex justify-center [animation-delay:280ms]">
                <QuietButton className="text-danger" onClick={() => act("delete_account")}>
                  {say("kdsDelete")}
                </QuietButton>
              </div>
            )}
          </>
        )}
      </div>
    </Page>
  );
}
