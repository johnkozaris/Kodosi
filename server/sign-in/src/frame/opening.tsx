import { Component, type ReactNode, Suspense, useLayoutEffect } from "react";

import { Way } from "../parts/text";
import { carriedShell, dropDrawn } from "./carry";
import { Page } from "./page";

interface Recovery {
  problem: string;
  action: string;
  /** Without it, the page loads again. */
  href?: string;
}

function Unavailable({ problem, action, href }: Recovery) {
  useLayoutEffect(() => {
    dropDrawn();
    document.getElementById("cursor")?.remove();
  }, []);
  return (
    <Page foot={null}>
      <h1 role="alert" className="mt-8 text-center font-mono text-title font-medium text-ink">
        {problem}
      </h1>
      <div className="mt-5 w-full max-w-[260px]">
        <Way {...(href ? { href } : { onClick: () => location.reload() })}>{action}</Way>
      </div>
    </Page>
  );
}

function Waiting() {
  if (carriedShell()) return null;
  return (
    <Page foot={null}>
      <div aria-busy="true" className="skeleton mt-8 h-4 w-36 rounded-full" />
    </Page>
  );
}

/** Stands in for a page while it loads, and when it does not open. */
export class Opening extends Component<{ recovery: () => Recovery; children: ReactNode }> {
  override state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  override render() {
    if (this.state.failed) return <Unavailable {...this.props.recovery()} />;
    return <Suspense fallback={<Waiting />}>{this.props.children}</Suspense>;
  }
}
