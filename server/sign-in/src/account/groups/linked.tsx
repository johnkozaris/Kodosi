import { BrandMark } from "../../parts/brands";
import { ItemRow, RowAction } from "../../parts/rows";
import type { Account, Linked } from "../keycloak";
import { say } from "../words";
import { type Act, Group, useList } from "./group";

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
            detail={connected && linkedUsername}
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
