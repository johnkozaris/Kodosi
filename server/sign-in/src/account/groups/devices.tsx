import { Monitor, Smartphone } from "lucide-react";

import { ItemRow, RowAction } from "../../parts/rows";
import { QuietButton } from "../../parts/text";
import { IconTile } from "../../parts/tile";
import type { Account, Device } from "../keycloak";
import { ago, named, say } from "../words";
import { Group, useList } from "./group";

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
