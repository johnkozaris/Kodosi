import {
  type ReactNode,
  type Ref,
  type RefObject,
  useId,
  useRef,
  useState,
  useTransition,
} from "react";

import { Shell } from "../../frame/shell";
import { cn } from "../../parts/cn";
import { rule } from "../../parts/rows";
import { Note } from "../../parts/text";
import type { Account } from "../keycloak";
import { sentence } from "../words";

export type Act = (action: string) => void;

export function Group({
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
export function useList<T>(account: Account, first: T[] | (() => T[])) {
  const [list, setList] = useState(first);
  const [busy, begin] = useTransition();
  const [note, setNote] = useState<string>();
  const heading = useRef<HTMLHeadingElement>(null);
  const remove = (
    path: string,
    change: (now: T[]) => T[],
    next: RefObject<HTMLElement | null> = heading,
  ) => {
    setNote(undefined);
    begin(async () => {
      try {
        await account.call(path, "DELETE");
        setList(change);
        next.current?.focus();
      } catch (error) {
        setNote(sentence(error));
      }
    });
  };
  return { list, busy, note, heading, remove };
}

export function Waiting() {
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
