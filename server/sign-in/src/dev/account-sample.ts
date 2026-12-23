import type { KcContext } from "../account/KcContext";
import {
  type Account,
  type Device,
  type Field,
  type Linked,
  type Person,
  type Program,
  Refused,
  type Way,
} from "../account/keycloak";
import { kcEnvDefaults } from "../kc.gen";

export const sampleProperties = {
  ...kcEnvDefaults,
  KODOSI_TERMS_URL: "https://kodosi.com/terms",
  KODOSI_PRIVACY_URL: "https://kodosi.com/privacy",
};

export const sampleContext = (locale: string): KcContext => ({
  themeType: "account",
  themeName: "kodosi",
  properties: sampleProperties,
  authServerUrl: "/",
  clientId: "account-console",
  locale,
  supportedLocales: {},
  realm: {
    name: "kodosi",
    registrationEmailAsUsername: false,
    isInternationalizationEnabled: false,
  },
  baseUrl: { path: "/" },
  isLinkedAccountsEnabled: true,
  isViewApplicationsEnabled: true,
  deleteAccountAllowed: true,
  msgJSON: "{}",
});

const daysAgo = (days: number) => Date.now() - days * 86_400_000;

/** Answers in the place of Keycloak, as the scene wants it. */
export function sampleAccount(scene: string, next: () => void): Account {
  const full = scene !== "account-new";
  const field = (name: string, readOnly: boolean): Field => ({
    name,
    required: true,
    readOnly,
    multivalued: false,
    ...(name === "email" && { annotations: { "kc.required.action.supported": true } }),
  });
  let person: Person = {
    username: "maya",
    email: "maya@kodosi.example",
    firstName: "Maya",
    lastName: "Chen",
    userProfileMetadata: {
      attributes: [
        field("username", true),
        field("email", true),
        field("firstName", false),
        field("lastName", false),
      ],
    },
  };
  const way = (type: string, action: string, days: number, more: object): Way => ({
    type,
    createAction: action,
    removeable: true,
    userCredentialMetadatas: full
      ? [{ credential: { id: type, createdDate: daysAgo(days), ...more } }]
      : [],
  });
  const ways: Way[] = [
    {
      type: "password",
      updateAction: "UPDATE_PASSWORD",
      removeable: false,
      userCredentialMetadatas: [{ credential: { id: "password", createdDate: daysAgo(41) } }],
    },
    way("otp", "CONFIGURE_TOTP", 40, { userLabel: "iPhone" }),
    way("webauthn-passwordless", "webauthn-register-passwordless", 12, {
      userLabel: "MacBook Pro",
    }),
    way("recovery-authn-codes", "CONFIGURE_RECOVERY_AUTHN_CODES", 40, {
      credentialData: '{"remainingCodes":9,"totalCodes":12}',
    }),
  ];
  const kodosi = { clientId: "kodosi-app", clientName: "Kodosi" };
  const device = (os: string, browser: string, days: number, clients = [kodosi]): Device => ({
    os,
    mobile: os === "iOS",
    sessions: [{ id: os, browser, clients, current: !days, lastAccess: daysAgo(days) / 1000 }],
  });
  const devices = [device("Mac OS X", "Chrome/143", 0)];
  if (full) devices.push(device("Linux", "Firefox/144", 0.125), device("iOS", "Safari/26", 2, []));
  const linked: Linked[] = [
    { providerAlias: "github", displayName: "GitHub", connected: full, linkedUsername: "maya" },
    { providerAlias: "google", displayName: "Google", connected: false },
    { providerAlias: "apple", displayName: "Apple", connected: false },
  ];
  const programs: Program[] = [{ ...kodosi, offlineAccess: true }];

  const answer = (path: string, method?: string, body?: unknown): unknown => {
    if (scene === "account-down") throw new Error("down");
    if (method === "POST") {
      const typed = body as Person;
      const empty = (["firstName", "lastName"] as const).find((name) => !typed[name]);
      if (empty)
        throw new Refused([{ field: empty, errorMessage: "error-user-attribute-required" }]);
      person = typed;
    }
    if (path === "/credentials") return ways;
    if (path === "/linked-accounts") return linked;
    if (path === "/sessions/devices") return devices;
    return path === "/applications" ? programs : person;
  };
  return {
    call: async (...asked) => {
      await new Promise((done) => setTimeout(done, 320));
      return answer(...asked) as never;
    },
    act: next,
    signOut: next,
    failed: scene === "account-failed",
  };
}
