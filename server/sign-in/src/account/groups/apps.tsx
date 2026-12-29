import { SquareTerminal } from "lucide-react";
import { type RefObject, useState } from "react";

import { ItemRow, RowAction } from "../../parts/rows";
import { IconTile } from "../../parts/tile";
import type { Account, Program } from "../keycloak";
import { named, say } from "../words";
import { Group, useList } from "./group";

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
