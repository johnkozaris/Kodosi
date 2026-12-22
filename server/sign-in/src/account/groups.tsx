import {
  Check,
  ChevronRight,
  FingerprintPattern,
  KeyRound,
  LifeBuoy,
  Monitor,
  Plus,
  Smartphone,
  SquareTerminal,
  Usb,
  X,
} from "lucide-react";
import { type ReactNode, type Ref, type RefObject, useId, useRef, useState } from "react";

import { Shell } from "../frame/shell";
import { fieldLabel } from "../login/i18n";
import { BrandMark } from "../parts/brands";
import { cn } from "../parts/cn";
import { ActionRow, composingKey, ItemRow, RowAction, RowIcon, rule } from "../parts/rows";
import { Note, QuietButton } from "../parts/text";
import { IconTile, type Tint } from "../parts/tile";
import type { Account, Device, Field, Linked, Program, Way } from "./keycloak";
import type { Profile } from "./profile";
import { ago, day, named, say, sentence, type WordKey } from "./words";

type Act = (action: string) => void;

function Group({
  title,
  heading,
  shell,
  first,
  busy,
  order = 0,
  note,
  noteId,
  under,
  children,
}: {
  title: string;
  heading?: Ref<HTMLHeadingElement>;
  shell?: Ref<HTMLDivElement>;
  first?: boolean;
  busy?: boolean;
  order?: number;
  note?: string | undefined;
  noteId?: string;
  under?: ReactNode;
  children: ReactNode;
}) {
  const id = useId();
  return (
    <section
      aria-labelledby={id}
      aria-busy={busy || undefined}
      className={cn("w-full", !first && "rise mt-7")}
      style={first ? undefined : { animationDelay: `${order * 70}ms` }}
    >
      <h2
        id={id}
        ref={heading}
        tabIndex={-1}
        className="px-[18px] pb-2 text-footnote font-semibold text-ink-muted outline-none"
      >
        {title}
      </h2>
      <Shell ref={shell} carries={!!first} busy={!!busy}>
        {children}
      </Shell>
      <div aria-live="polite">{note && <Note text={note} id={noteId ?? `${id}-note`} />}</div>
      {under && <div className="mt-3 flex justify-center">{under}</div>}
    </section>
  );
}

/** A list that Keycloak keeps. The person takes one thing out of it at a time. */
function useList<T>(account: Account, first: T[] | (() => T[])) {
  const [list, setList] = useState(first);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string>();
  const heading = useRef<HTMLHeadingElement>(null);
  const remove = async (
    path: string,
    change: (now: T[]) => T[],
    next: RefObject<HTMLElement | null> = heading,
  ) => {
    setBusy(true);
    setNote(undefined);
    try {
      await account.call(path, "DELETE");
      setList(change);
      next.current?.focus();
    } catch (error) {
      setNote(sentence(error));
    }
    setBusy(false);
  };
  return { list, busy, note, heading, remove };
}

function Waiting() {
  return (
    <div aria-hidden>
      {[112, 148, 96].map((width) => (
        <div
          key={width}
          className={cn(rule, "flex h-14 items-center gap-3 pr-4 pl-4 before:left-[58px]")}
        >
          <span className="squircle skeleton size-[30px]" />
          <span className="skeleton h-2.5 rounded-full" style={{ width }} />
        </div>
      ))}
    </div>
  );
}

interface Look {
  icon: ReactNode;
  tint: Tint;
  name: WordKey;
  add: WordKey;
  hint?: WordKey;
  /** There is one set of them. This makes a new one in its place. */
  again?: WordKey;
}

const WAYS: Record<string, Look> = {
  password: {
    icon: <KeyRound />,
    tint: "shell",
    name: "kdsPassword",
    add: "passwordSet",
  },
  "webauthn-passwordless": {
    icon: <FingerprintPattern />,
    tint: "copper",
    name: "kdsWayPasskey",
    add: "requiredAction.webauthn-register-passwordless",
    hint: "passkeyHint",
  },
  otp: {
    icon: <Smartphone />,
    tint: "violet",
    name: "authenticator",
    add: "authenticatorAdd",
    hint: "authenticatorHint",
  },
  webauthn: {
    icon: <Usb />,
    tint: "graphite",
    name: "securityKey",
    add: "requiredAction.webauthn-register",
  },
  "recovery-authn-codes": {
    icon: <LifeBuoy />,
    tint: "teal",
    name: "recovery-codes-label-default",
    add: "recovery-codes-label-default",
    hint: "recoveryHint",
    again: "recoveryAgain",
  },
};

function WayRows({ way, look, act }: { way: Way; look: Look; act: Act }) {
  const { type, createAction, updateAction, removeable } = way;
  const held = way.userCredentialMetadatas.map(({ credential }) => credential);
  const tile = <IconTile tint={look.tint} icon={look.icon} />;
  const name = say(look.name);
  return (
    <>
      {held.map(({ id, userLabel, createdDate = 0, credentialData = "{}" }) => {
        const since =
          createdDate > 0 && say(type === "password" ? "changed" : "added", day(createdDate));
        if (updateAction) {
          return (
            <ActionRow
              key={id}
              type="button"
              tile={tile}
              title={name}
              detail={since}
              onClick={() => act(updateAction)}
            />
          );
        }
        const label = look.again ? undefined : userLabel;
        const { remainingCodes, totalCodes } = JSON.parse(credentialData);
        return (
          <ItemRow
            key={id}
            tile={tile}
            title={label || name}
            detail={
              look.again
                ? say("recoveryLeft", remainingCodes, totalCodes)
                : [label && name, since].filter(Boolean).join(" · ")
            }
            end={
              <>
                {look.again && createAction && (
                  <RowAction onClick={() => act(createAction)}>{say(look.again)}</RowAction>
                )}
                {removeable && (
                  <RowIcon
                    label={`${say("kdsRemove")}: ${label ? `${label} (${name})` : name}`}
                    onClick={() => act(`delete_credential:${id}`)}
                  >
                    <X strokeWidth={2.2} />
                  </RowIcon>
                )}
              </>
            }
          />
        );
      })}
      {createAction && !(look.again && held.length) && (
        <ActionRow
          type="button"
          tile={
            held.length ? (
              <span
                aria-hidden
                className="squircle grid size-[30px] shrink-0 place-items-center border border-dashed border-ink-faint text-ink-muted"
              >
                <Plus className="size-4" strokeWidth={2.2} />
              </span>
            ) : (
              tile
            )
          }
          title={say(look.add)}
          detail={!held.length && look.hint && say(look.hint)}
          onClick={() => act(createAction)}
        />
      )}
    </>
  );
}

export function SignIn({
  ways,
  act,
  leaving,
  shell,
  failed,
}: {
  ways: Way[] | undefined;
  act: Act;
  leaving: boolean;
  shell: Ref<HTMLDivElement>;
  failed: boolean | undefined;
}) {
  const known = Object.entries(WAYS).flatMap(([type, look]) =>
    (ways ?? []).filter((way) => way.type === type).map((way) => ({ way, look })),
  );
  if (ways && !known.length) return null;
  return (
    <Group
      title={say("signIn")}
      shell={shell}
      first
      busy={!ways || leaving}
      note={failed ? say("failed") : undefined}
    >
      {ways ? (
        known.map(({ way, look }) => <WayRows key={way.type} way={way} look={look} act={act} />)
      ) : (
        <Waiting />
      )}
    </Group>
  );
}

export function LinkedAccounts({
  account,
  linked,
  act,
  order,
}: {
  account: Account;
  linked: Linked[];
  act: Act;
  order: number;
}) {
  const { list, busy, note, heading, remove } = useList(account, linked);
  if (!list.length) return null;
  return (
    <Group title={say("linked")} heading={heading} order={order} busy={busy} note={note}>
      {list.map(({ providerAlias: alias, displayName, connected, linkedUsername }) => {
        const action = say(connected ? "kdsRemove" : "addOne");
        const unlink = () =>
          remove(`/linked-accounts/${encodeURIComponent(alias)}`, (now) =>
            now.map((one) => (one.providerAlias === alias ? { ...one, connected: false } : one)),
          );
        return (
          <ItemRow
            key={alias}
            tile={
              <span
                aria-hidden
                className="well squircle grid size-[30px] shrink-0 place-items-center text-ink"
              >
                <BrandMark alias={alias} />
              </span>
            }
            title={displayName}
            detail={
              connected &&
              linkedUsername && <span className="block truncate">{linkedUsername}</span>
            }
            end={
              <RowAction
                aria-label={`${action}: ${displayName}`}
                disabled={busy}
                onClick={() => (connected ? void unlink() : act(`idp_link:${alias}`))}
              >
                {action}
              </RowAction>
            }
          />
        );
      })}
    </Group>
  );
}

type Session = Device["sessions"][number] & Pick<Device, "os" | "mobile">;

/** Every session once, this one first. Keycloak can list one twice, online and offline. */
function sessionsOf(devices: Device[]): Session[] {
  const found = new Map<string, Session>();
  for (const { sessions, ...device } of devices) {
    for (const session of sessions) {
      const twin = found.get(session.id);
      found.set(session.id, {
        ...device,
        ...session,
        current: !!(session.current || twin?.current),
        lastAccess: Math.max(session.lastAccess, twin?.lastAccess ?? 0),
        clients: [...(twin?.clients ?? []), ...session.clients],
      });
    }
  }
  return [...found.values()].toSorted(
    (a, b) => Number(b.current) - Number(a.current) || b.lastAccess - a.lastAccess,
  );
}

function browserName(session: Session): string {
  const [browser = "", os = ""] = [session.browser?.split("/")[0], session.os].map((name) =>
    name?.replace(/^(Other|Unknown)$/i, ""),
  );
  const program = browser.replace(/^Mobile | Mobile$/g, "");
  const system = os.replace(/^Mac OS X$/i, "macOS");
  if (program && system) return say("browserOn", program, system);
  return program || system || say("browserUnknown");
}

export function SignedIn({
  account,
  devices,
  clientId,
  order,
}: {
  account: Account;
  devices: Device[];
  /** The account page itself, which is no news in this list. */
  clientId: string;
  order: number;
}) {
  const { list, busy, note, heading, remove } = useList(account, () => sessionsOf(devices));
  return (
    <Group
      title={say("signedIn")}
      heading={heading}
      order={order}
      busy={busy}
      note={note}
      under={
        list.filter(({ current }) => !current).length > 1 && (
          <QuietButton
            disabled={busy}
            onClick={() =>
              void remove("/sessions?current=false", (now) => now.filter(({ current }) => current))
            }
          >
            {say("kdsSignOutOthers")}
          </QuietButton>
        )
      }
    >
      {list.map((session) => {
        const { id, current, mobile, lastAccess } = session;
        const name = browserName(session);
        const programs = session.clients
          .filter((client) => client.clientId !== clientId)
          .map((client) => named(client.clientName || client.clientId));
        return (
          <ItemRow
            key={id}
            tile={
              <IconTile
                tint={current ? "green" : "graphite"}
                icon={mobile ? <Smartphone /> : <Monitor />}
              />
            }
            title={name}
            detail={[...new Set(programs), current ? say("now") : ago(lastAccess * 1000)].join(
              " · ",
            )}
            end={
              current ? (
                <span className="mr-1.5 rounded-full bg-ready-soft px-2 py-[3px] text-caption font-medium text-ready">
                  {say("thisBrowser")}
                </span>
              ) : (
                <RowAction
                  aria-label={`${say("kdsSignOut")}: ${name}`}
                  disabled={busy}
                  onClick={() =>
                    void remove(`/sessions/${encodeURIComponent(id)}`, (now) =>
                      now.filter((one) => one.id !== id),
                    )
                  }
                >
                  {say("kdsSignOut")}
                </RowAction>
              )
            }
          />
        );
      })}
    </Group>
  );
}

export function Apps({
  account,
  programs,
  home,
  order,
}: {
  account: Account;
  programs: Program[];
  /** Takes the focus when the last app is gone, and this group with it. */
  home: RefObject<HTMLElement | null>;
  order: number;
}) {
  const { list, busy, note, heading, remove } = useList(account, () =>
    programs.filter(({ consent, offlineAccess }) => consent || offlineAccess),
  );
  const [asked, setAsked] = useState<string>();
  if (!list.length) return null;
  return (
    <Group title={say("apps")} heading={heading} order={order} busy={busy} note={note}>
      {list.map(({ clientId, clientName, offlineAccess }) => {
        const name = named(clientName || clientId);
        const action = say(
          asked === clientId ? "signOutEverywhere" : offlineAccess ? "kdsSignOut" : "kdsRemove",
        );
        return (
          <ItemRow
            key={clientId}
            tile={<IconTile tint="shell" icon={<SquareTerminal />} />}
            title={name}
            detail={offlineAccess && say("staysSignedIn")}
            end={
              <RowAction
                aria-label={`${action}: ${name}`}
                disabled={busy}
                onBlur={() => setAsked(undefined)}
                onClick={() => {
                  if (offlineAccess && asked !== clientId) return setAsked(clientId);
                  setAsked(undefined);
                  void remove(
                    `/applications/${encodeURIComponent(clientId)}/consent`,
                    (now) => now.filter((one) => one.clientId !== clientId),
                    list.length > 1 ? heading : home,
                  );
                }}
              >
                {action}
              </RowAction>
            }
          />
        );
      })}
    </Group>
  );
}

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
