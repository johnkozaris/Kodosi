import { type RefObject, useEffect, useLayoutEffect, useRef, useState } from "react";

import { handOver } from "./carry";
import { type Cursor, liveCursor } from "./cursor";

// A browser does not tell a page that its request for the next one was lost.
const LOST_MS = 20_000;

/** Whether the page waits for the next one, which takes over the shell and the cursor. */
export function useLeaving({
  shell,
  title = "",
  waits,
  onReturn,
}: {
  shell: RefObject<Element | null>;
  title?: string;
  waits: boolean;
  onReturn?: () => void;
}) {
  const [leaving, setLeaving] = useState(false);
  const cursor = useRef<Cursor | null>(null);

  useEffect(() => {
    const live = liveCursor();
    cursor.current = live;
    return () => live?.destroy();
  }, []);
  useEffect(() => cursor.current?.works(leaving || waits), [leaving, waits]);

  useEffect(() => {
    if (!leaving) return;
    const timer = window.setTimeout(() => setLeaving(false), LOST_MS);
    return () => clearTimeout(timer);
  }, [leaving]);

  useLayoutEffect(() => {
    const listening = new AbortController();
    const { signal } = listening;
    const leave = () => handOver(shell.current, cursor.current?.box() ?? null, title);
    const back = ({ persisted }: PageTransitionEvent) => {
      if (persisted) (onReturn ?? (() => setLeaving(false)))();
    };
    window.addEventListener("pagehide", leave, { signal });
    window.addEventListener("pageshow", back, { signal });
    return () => listening.abort();
  }, [shell, title, onReturn]);

  return [leaving, setLeaving] as const;
}
