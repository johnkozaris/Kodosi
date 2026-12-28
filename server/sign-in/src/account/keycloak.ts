import type { KcContext } from "./KcContext";

// What Keycloak's account API answers, as far as this page shows it.

export interface Person {
  username?: string;
  email?: string;
  firstName?: string;
  lastName?: string;
  attributes?: Record<string, string[]>;
  userProfileMetadata?: { attributes: Field[] };
}

export interface Field {
  name: string;
  displayName?: string;
  required: boolean;
  readOnly: boolean;
  multivalued: boolean;
  annotations?: Record<string, unknown>;
}

export interface Way {
  type: string;
  createAction?: string;
  updateAction?: string;
  removeable: boolean;
  userCredentialMetadatas: { credential: Credential }[];
}

interface Credential {
  id: string;
  userLabel?: string;
  createdDate?: number;
  /** JSON. For recovery codes, it says how many are left. */
  credentialData?: string;
}

export interface Device {
  os?: string;
  mobile: boolean;
  sessions: {
    id: string;
    lastAccess: number;
    browser?: string;
    current?: boolean;
    clients: { clientId: string; clientName?: string }[];
  }[];
}

export interface Linked {
  providerAlias: string;
  displayName: string;
  connected: boolean;
  linkedUsername?: string;
}

export interface Program {
  clientId: string;
  clientName?: string;
  offlineAccess: boolean;
  consent?: unknown;
}

export interface Problem {
  field?: string;
  errorMessage: string;
  params?: (string | null)[];
}

/** Keycloak does not give this to the person, or does not have it. */
export class Denied extends Error {}

/** Keycloak did not take a change and says why. */
export class Refused extends Error {
  readonly problems: Problem[];

  constructor(problems: Problem[]) {
    super("refused");
    this.problems = problems;
  }
}

export interface Account {
  call: <T = void>(path: string, method?: "POST" | "DELETE", body?: unknown) => Promise<T>;
  /** Leaves for a page of Keycloak that does this and comes back. */
  act: (action: string) => void;
  signOut: () => void;
  /** Whether the person comes back from an action that did not work. The first answer brings it. */
  failed?: boolean;
}

if (!Promise.withResolvers)
  Promise.withResolvers = <T>() => {
    let resolve!: PromiseWithResolvers<T>["resolve"];
    let reject!: PromiseWithResolvers<T>["reject"];
    const promise = new Promise<T>((keep, refuse) => {
      resolve = keep;
      reject = refuse;
    });
    return { promise, resolve, reject };
  };

/** The seconds that this device's clock is ahead of Keycloak's, which takes no proof from the future. */
async function clockSkew(realmUrl: string): Promise<number | null> {
  try {
    const asked = Date.now();
    const answer = await fetch(`${realmUrl}/kodosi-time`, { cache: "no-store" });
    const { now } = (await answer.json()) as { now?: unknown };
    if (!answer.ok || typeof now !== "number" || !Number.isFinite(now)) return null;
    return Math.round(((asked + Date.now()) / 2 - now) / 1000);
  } catch {
    return null;
  }
}

export async function openAccount(kcContext: KcContext): Promise<Account> {
  const { default: Keycloak } = await import("keycloak-js");
  const { authServerUrl, clientId, locale, realm, baseUrl } = kcContext;
  const realmUrl = `${authServerUrl.replace(/\/+$/, "")}/realms/${encodeURIComponent(realm.name)}`;
  const keycloak = new Keycloak({ url: authServerUrl, realm: realm.name, clientId });
  let opened: Promise<unknown> | undefined;
  const open = async () => {
    const skew = await clockSkew(realmUrl);
    await keycloak.init({
      onLoad: "login-required",
      checkLoginIframe: false,
      logoutMethod: "POST",
      locale,
      ...(skew !== null && { timeSkew: skew, dpopConfig: { mode: "auto" } }),
    });
  };

  // The page is about to leave, so nobody waits for this answer.
  const signIn = () => {
    void keycloak.login();
    return new Promise<never>(() => {});
  };

  const account: Account = {
    call: async (path, method, body) => {
      // The first request signs in. By then the page has its card, which the next one goes on from.
      opened ??= open();
      await opened;
      try {
        await keycloak.updateToken(5);
      } catch (error) {
        if (keycloak.token) throw error;
        return signIn();
      }
      const response = await keycloak.fetch(`${realmUrl}/account${path}`, {
        method: method ?? "GET",
        headers: {
          Accept: "application/json",
          Authorization: `Bearer ${keycloak.token}`,
          ...(body !== undefined && { "Content-Type": "application/json" }),
        },
        ...(body !== undefined && { body: JSON.stringify(body) }),
      });
      if (response.status === 401) return signIn();
      // A change that went well has no answer.
      if (response.ok) return method ? undefined : response.json();
      const data = await response.json().catch(() => undefined);
      const problems = data?.errors ?? (data?.errorMessage ? [data] : []);
      if (problems.length) throw new Refused(problems);
      const denied = response.status === 403 || response.status === 404;
      throw denied ? new Denied(`${response.status}`) : new Error(`${response.status}`);
    },
    act: (action) => void keycloak.login({ action }),
    signOut: () => void keycloak.logout({ redirectUri: location.origin + baseUrl.path }),
  };
  keycloak.onActionUpdate = (status) => {
    account.failed = status === "error";
  };
  return account;
}
