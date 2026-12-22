import type { ComponentProps, ReactNode } from "react";

import { plain, say } from "../login/i18n";
import { buttonClass } from "./button";
import { cn } from "./cn";

export const NOTE_ID = "page-note";

const TONES = {
  error: { text: "text-danger", dot: "bg-danger" },
  warning: { text: "text-ink", dot: "bg-caution" },
  info: { text: "text-ink-muted", dot: "bg-ink-faint" },
  success: { text: "text-ink-muted", dot: "bg-ink-faint" },
};

export function Note({
  type = "error",
  text,
  id = NOTE_ID,
}: {
  type?: keyof typeof TONES;
  text: string;
  id?: string;
}) {
  const tone = TONES[type];
  return (
    <p
      id={id}
      className={cn(
        "rise mx-auto mt-3.5 max-w-[44ch] text-center text-footnote text-balance",
        tone.text,
      )}
    >
      <span
        aria-hidden
        className={cn("mr-2 inline-block size-1.5 rounded-full align-middle", tone.dot)}
      />
      {plain(text)}
    </p>
  );
}

const quiet =
  "rounded-md text-footnote font-medium text-accent-strong underline-offset-3 hover:underline disabled:pointer-events-none disabled:opacity-45 pointer-coarse:inline-flex pointer-coarse:min-h-11 pointer-coarse:items-center pointer-coarse:px-2";

export function QuietLink({ className, children, ...link }: ComponentProps<"a">) {
  return (
    <a {...link} className={cn(quiet, className)}>
      {children}
    </a>
  );
}

export function QuietButton({ className, ...button }: ComponentProps<"button">) {
  return <button type="button" {...button} className={cn(quiet, className)} />;
}

/** Ends a step that the account page or an app asked for. */
export function CancelAction({ children = say("kdsCancel"), ...button }: ComponentProps<"button">) {
  return (
    <QuietButton type="submit" name="cancel-aia" value="true" {...button}>
      {children}
    </QuietButton>
  );
}

const way = "h-11 w-full min-w-0 gap-2.5 px-3 text-[14.5px]";

export function Way({
  icon,
  children,
  href,
  mark,
  ...props
}: {
  icon?: ReactNode;
  children: ReactNode;
  href?: string;
  mark?: string | undefined;
} & Omit<ComponentProps<"button">, "children">) {
  const inside = (
    <>
      {icon}
      <span className="truncate">{children}</span>
      {mark && (
        <span title={mark} className="size-1.5 shrink-0 rounded-full bg-accent">
          <span className="sr-only">{mark}</span>
        </span>
      )}
    </>
  );
  const look = buttonClass({ variant: "secondary", className: way });
  if (href) {
    return (
      <a
        href={href}
        id={props.id}
        aria-label={props["aria-label"]}
        onClick={props.onClick as never}
        className={look}
      >
        {inside}
      </a>
    );
  }
  return (
    <button type="button" {...props} className={look}>
      {inside}
    </button>
  );
}
