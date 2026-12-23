import type { ExtendKcContext } from "keycloakify/login";
import type { ComponentType } from "react";
import type { KcEnvName, ThemeName } from "../kc.gen";

type CodeFlow = "sign-up" | "reset" | "account";
type Turnstile = { turnstileSiteKey: string; isResetFlow?: boolean; isRegistrationFlow?: boolean };

// Keycloakify reads the names of our own pages from this file.
type OwnPages = {
  "turnstile-form.ftl": Turnstile;
  "turnstile-registration-form.ftl": Turnstile;
  "login-idp-link-confirm.ftl": { idpDisplayName?: string };
  "login-idp-link-confirm-override.ftl": { brokerContext?: { username: string } };
  "register.ftl": { kodosiEmail?: string };
  "kodosi-email.ftl": { kodosiFlow: CodeFlow; kodosiEmail?: string; kodosiBack: boolean };
  "kodosi-code.ftl": {
    kodosiFlow: CodeFlow;
    kodosiEmail?: string;
    kodosiLogin?: string;
    kodosiDigits: number;
    kodosiWait: number;
    kodosiResent: boolean;
  };
};

export type KcContext = ExtendKcContext<
  { themeName: ThemeName; properties: Record<KcEnvName, string> },
  OwnPages
>;

/** What Keycloak sends for a page. A page is a component that takes it as its props. */
export type Page<Id extends KcContext["pageId"]> = Extract<KcContext, { pageId: Id }>;

export type Pages = { [Id in KcContext["pageId"]]?: ComponentType<Page<Id>> };
