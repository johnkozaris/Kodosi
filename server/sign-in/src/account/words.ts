import { i18n, sayLength, say as sayShared, speak } from "../login/i18n";
import type { KcContext } from "./KcContext";
import { type Problem, Refused } from "./keycloak";

const en = {
  title: "Your account",
  signIn: "Sign-in",
  signedIn: "Where you are signed in",
  details: "Your details",
  linked: "Linked accounts",
  apps: "Apps with access",

  passwordSet: "Set a password",
  changed: "Changed {0}",
  added: "Added {0}",
  passkeyHint: "Your fingerprint, your face or your PIN, with no password.",
  authenticator: "Authenticator app",
  authenticatorAdd: "Add an authenticator app",
  authenticatorHint: "A code from an app on your phone, for each sign-in.",
  securityKey: "Security key",
  recoveryHint: "For a sign-in when you do not have your phone.",
  recoveryLeft: "{0} of {1} left",
  recoveryAgain: "New codes",

  thisBrowser: "This browser",
  now: "Active now",
  browserOn: "{0} on {1}",
  browserUnknown: "A browser",
  signOutEverywhere: "Sign out on every computer?",
  staysSignedIn: "Stays signed in on your computers",
  addOne: "Add",

  saved: "Saved",
  notSaved: "Not saved",
  unreachable: "Your account did not open.",
  failed: "That did not work.",
  emailTaken: "A different account has that email.",
  readOnly: "You cannot change this here.",
};

type OwnKey = keyof typeof en;
type SharedKey = Parameters<typeof sayShared>[0];
export type WordKey = OwnKey | SharedKey;
export type Table = Record<OwnKey, string>;

const TABLES: Record<string, () => Promise<{ default: Table }>> = {
  de: () => import("./words/de"),
  el: () => import("./words/el"),
  es: () => import("./words/es"),
  fr: () => import("./words/fr"),
  it: () => import("./words/it"),
  ja: () => import("./words/ja"),
  ko: () => import("./words/ko"),
  zh: () => import("./words/zh"),
};

let own: Record<string, string> = en;
let keycloak: Record<string, string> = {};

/** This page has a few words of its own, one file for each language. */
export async function loadWords({ themeName, locale, msgJSON }: KcContext): Promise<void> {
  speak({
    themeName,
    realm: { internationalizationEnabled: true },
    locale: { currentLanguageTag: locale, supported: [] },
    "x-keycloakify": { messages: {} },
  });
  keycloak = JSON.parse(msgJSON);
  const load = TABLES[locale.split("-")[0] ?? ""];
  own = (await load?.().catch(() => undefined))?.default ?? en;
}

export function say(key: WordKey, ...values: (string | number)[]): string {
  const text = own[key];
  if (text === undefined) return sayShared(key as SharedKey, ...values);
  return text.replace(/\{(\d)\}/g, (_, i) => `${values[Number(i)] ?? ""}`);
}

/** The name of a program or a field. Keycloak's own have a key, such as `${client_account}`. */
export function named(name: string): string {
  const key = /^\$\{(.+)\}$/.exec(name)?.[1];
  return key ? (keycloak[key] ?? key) : name;
}

function problemWords({ errorMessage, params = [] }: Problem): string {
  switch (errorMessage) {
    case "error-user-attribute-required":
    case "error-invalid-blank":
    case "error-empty":
      return say("kdsFill");
    case "error-invalid-email":
      return say("invalidEmailMessage");
    case "error-invalid-length":
    case "error-invalid-length-too-long":
    case "error-invalid-length-too-short":
      return sayLength(Number(params[1]), Number(params[2]));
    case "error-person-name-invalid-character":
    case "error-username-invalid-character":
      return say("error-person-name-invalid-character");
    case "emailExistsMessage":
      return say("emailTaken");
    case "usernameExistsMessage":
      return say("usernameExistsMessage");
    case "error-user-attribute-read-only":
    case "readOnlyUserMessage":
    case "readOnlyUsernameMessage":
    case "updateReadOnlyAttributesRejectedMessage":
      return say("readOnly");
  }
  const theirs = keycloak[errorMessage];
  if (theirs) return theirs.replace(/\{\{param_(\d)\}\}/g, (_, i) => named(params[i] ?? ""));
  return /\s/.test(errorMessage) ? errorMessage : say("failed");
}

/** Why a change did not work. */
export function sentence(error: unknown): string {
  const problem = error instanceof Refused ? error.problems[0] : undefined;
  return problem ? problemWords(problem) : say("failed");
}

const HOUR = 3_600_000;

export function day(time: number): string {
  const thisYear = new Date(time).getFullYear() === new Date().getFullYear();
  return new Intl.DateTimeFormat(
    i18n.currentLanguage.languageTag,
    thisYear ? { day: "numeric", month: "long" } : { dateStyle: "long" },
  ).format(time);
}

export function ago(time: number): string {
  const relative = new Intl.RelativeTimeFormat(i18n.currentLanguage.languageTag, {
    numeric: "auto",
  });
  const passed = Date.now() - time;
  if (passed < HOUR) return relative.format(-Math.max(1, Math.floor(passed / 60_000)), "minute");
  if (passed < 24 * HOUR) return relative.format(-Math.floor(passed / HOUR), "hour");
  return relative.format(-Math.floor(passed / (24 * HOUR)), "day");
}
