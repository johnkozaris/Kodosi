import { FingerprintPattern, KeyRound, LifeBuoy, Plus, Smartphone, Usb, X } from "lucide-react";
import type { ReactNode, Ref } from "react";

import { ActionRow, ItemRow, RowAction, RowIcon } from "../../parts/rows";
import { IconTile, type Tint } from "../../parts/tile";
import type { Way } from "../keycloak";
import { day, say, type WordKey } from "../words";
import { type Act, Group, Waiting } from "./group";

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
