import { createGetKcContextMock } from "keycloakify/login/KcContext";

import { startAccount } from "../account/start";
import { dropDrawn } from "../frame/carry";
import { themeNames } from "../kc.gen";
import { dropCode, keepCode } from "../login/device";
import { say, speak } from "../login/i18n";
import KcPage from "../login/KcPage";
import { sampleAccount, sampleContext, sampleProperties } from "./account-sample";

const LANGUAGES = ["de", "el", "en", "es", "fr", "it", "ja", "ko", "zh-CN"];

const query = new URLSearchParams(location.search);
const shown = query.get("scene") ?? "sign-in";
const language = query.get("lang") ?? "en";
// Only the page, for a sheet or a picture.
const bare = query.has("bare");
const to = (name: string, lang = language) =>
  `?${new URLSearchParams({ scene: name, lang, ...(bare && { bare: "1" }) })}`;

const { getKcContextMock } = createGetKcContextMock({
  kcContextExtension: { themeName: themeNames[0], properties: sampleProperties },
  kcContextExtensionPerPage: {},
});
const locale = {
  currentLanguageTag: language,
  supported: bare
    ? []
    : LANGUAGES.map((tag) => ({ languageTag: tag, label: tag, url: to(shown, tag) })),
};
const sample = (pageId: string, sent: object = {}) =>
  getKcContextMock({ pageId: pageId as "login.ftl", overrides: { locale, ...sent } });
speak(sample("login.ftl"));

type Key = Parameters<typeof say>[0];

const says = (type: string, key: Key, ...values: string[]) => ({
  message: { type, summary: say(key, ...values) },
});
const refuses = (field: string, key: Key, ...values: string[]) => ({
  messagesPerField: {
    existsError: (...fields: string[]) => fields.includes(field),
    get: () => say(key, ...values),
  },
});

const CODE = "WDJB-MJHT";
const EMAIL = "maya@kodosi.example";
const PASSES = "1x00000000000000000000AA";
const BLOCKS = "2x00000000000000000000AB";
const ASKS = "3x00000000000000000000FF";

const person = { auth: { showUsername: true, attemptedUsername: "maya" } };
const own = { isAppInitiatedAction: true };
const client = {
  clientId: "kodosi-app",
  name: "Kodosi",
  attributes: { "oauth2.device.authorization.grant.enabled": "true" },
};
const open = {
  realm: { rememberMe: false },
  social: {
    providers: ["GitHub", "Google", "Apple"].map((displayName) => ({
      alias: displayName.toLowerCase(),
      providerId: displayName.toLowerCase(),
      displayName,
      loginUrl: "#",
    })),
  },
};
const asks = {
  oauth: {
    clientScopesRequested: [
      { consentScreenText: "${profileScopeConsentText}" },
      { consentScreenText: "${offlineAccessScopeConsentText}" },
    ],
  },
};
const policy = { passwordPolicies: { length: 12, notUsername: true, notEmail: true } };
const terms = {
  termsAcceptanceRequired: true,
  "x-keycloakify": { messages: { termsText: '<a href="https://kodosi.com/terms">Terms</a>' } },
};
const turnstile = (turnstileSiteKey: string) => ({ turnstileRequired: true, turnstileSiteKey });
const injected = {
  scripts: [`/config.js?siteKey=${PASSES}`, "/resources/js/turnstile-injector.js"],
};
const about = (username?: string, name = username && "Maya", email = username && EMAIL) => ({
  profile: {
    attributesByName: {
      username: {
        value: username,
        validators: { pattern: { pattern: "^[a-z0-9_-]+$", "error-message": "kdsUsernameRule" } },
      },
      email: { value: email, validators: { pattern: undefined } },
      firstName: { value: name, required: false },
      lastName: { value: name && "Chen", required: false },
    },
  },
});
const joins = { ...about(), ...terms, passwordRequired: false, kodosiEmail: EMAIL };
const mails = (kodosiFlow: string, kodosiEmail?: string) => ({
  kodosiFlow,
  kodosiEmail,
  kodosiDigits: 8,
  kodosiWait: 60,
});

/** A page, what Keycloak sends for it, and what happened before. Sending goes to the next page. */
const SCENES: Record<string, [pageId: string, sent?: object, before?: () => void]> = {
  device: ["login-oauth2-device-verify-user-code.ftl"],
  "device-app": [
    "login-oauth2-device-verify-user-code.ftl",
    {},
    () => history.replaceState(null, "", `#${CODE}`),
  ],
  "device-wrong": [
    "login-oauth2-device-verify-user-code.ftl",
    says("error", "oauth2DeviceInvalidUserCodeMessage"),
  ],
  "sign-in": ["login.ftl", { ...open, client }, () => keepCode(CODE)],
  "sign-in-plain": ["login.ftl"],
  "sign-in-wrong": [
    "login.ftl",
    { ...open, login: { username: "maya" }, ...refuses("username", "invalidUserMessage") },
  ],
  "sign-in-passkey": ["login.ftl", { ...open, enableWebAuthnConditionalUI: true }],
  code: ["login-otp.ftl", { ...person, otpLogin: { userOtpCredentials: [] } }],
  "code-apps": ["login-otp.ftl", person],
  "code-wrong": [
    "login-otp.ftl",
    {
      ...person,
      otpLogin: { userOtpCredentials: [] },
      ...refuses("totp", "invalidTotpMessage"),
    },
  ],
  check: ["login-oauth-grant.ftl", { ...asks, client }, () => keepCode(CODE)],
  connect: ["login-oauth-grant.ftl", { ...asks, client }],
  grant: ["login-oauth-grant.ftl", { ...asks, client: { clientId: "Calendar for Mac" } }],
  done: ["info.ftl", { messageHeader: "oauth2DeviceVerificationCompleteHeader" }],
  denied: ["error.ftl", says("error", "oauth2DeviceConsentDeniedMessage")],

  name: ["login-username.ftl", open],
  password: ["login-password.ftl", person],
  "recovery-code": ["login-recovery-authn-code-input.ftl", person],
  passkey: ["webauthn-authenticate.ftl", person],
  "passkey-failed": ["webauthn-error.ftl", says("error", "webauthn-error-api-get")],
  ways: [
    "select-authenticator.ftl",
    {
      auth: {
        ...person.auth,
        authenticationSelections: ["webauthn-passwordless", "password", "otp", "recovery"].map(
          (displayName, i) => ({ authExecId: `${i}`, displayName }),
        ),
      },
    },
  ],
  expired: ["login-page-expired.ftl"],

  "check-join": ["turnstile-registration-form.ftl", turnstile(PASSES)],
  email: ["kodosi-email.ftl", { kodosiFlow: "sign-up" }],
  "email-wrong": [
    "kodosi-email.ftl",
    {
      kodosiFlow: "sign-up",
      kodosiEmail: "maya@kodosi",
      ...refuses("email", "invalidEmailMessage"),
    },
  ],
  "mail-code": ["kodosi-code.ftl", mails("sign-up", EMAIL)],
  "mail-code-gmail": ["kodosi-code.ftl", { ...mails("sign-up", "maya@gmail.com"), kodosiWait: 0 }],
  "mail-code-wrong": [
    "kodosi-code.ftl",
    { ...mails("sign-up", EMAIL), ...refuses("code", "kdsCodeWrong") },
  ],
  "mail-code-resent": ["kodosi-code.ftl", { ...mails("sign-up", EMAIL), kodosiResent: true }],
  "mail-code-later": [
    "kodosi-code.ftl",
    { ...mails("sign-up", EMAIL), kodosiWait: 0, ...says("error", "kdsCodeLater") },
  ],
  register: ["register.ftl", { ...joins, ...turnstile(PASSES) }],
  "register-rule": ["register.ftl", { ...joins, ...about("maya.chen") }],
  "register-taken": [
    "register.ftl",
    { ...joins, ...about("maya"), ...refuses("username", "usernameExistsMessage") },
  ],
  "register-ask": ["register.ftl", { ...joins, ...about("maya"), ...turnstile(ASKS) }],
  "register-blocked": ["register.ftl", { ...joins, ...about("maya"), ...turnstile(BLOCKS) }],
  "register-password": [
    "register.ftl",
    {
      ...about("maya"),
      ...terms,
      ...policy,
      ...refuses("password", "invalidPasswordMinLengthMessage", "12"),
    },
  ],
  "email-account": ["kodosi-email.ftl", { ...mails("account", EMAIL), kodosiBack: true }],
  "mail-code-account": ["kodosi-code.ftl", mails("account", EMAIL)],

  forgot: ["login-reset-password.ftl", injected],
  "forgot-refused": [
    "login-reset-password.ftl",
    { ...injected, ...says("error", "turnstileVerificationFailed") },
  ],
  "check-page": ["turnstile-form.ftl", { ...turnstile(PASSES), isResetFlow: true }],
  "mail-code-reset": ["kodosi-code.ftl", { ...mails("reset"), kodosiLogin: "maya" }],
  "new-password": ["login-update-password.ftl", { ...policy, ...person }],

  account: ["account"],
  "account-new": ["account"],
  "account-failed": ["account"],
  "account-down": ["account"],
  authenticator: ["login-config-totp.ftl", own],
  "authenticator-key": ["login-config-totp.ftl", { ...own, mode: "manual" }],
  "recovery-list": ["login-recovery-authn-code-config.ftl", own],
  "passkey-new": ["webauthn-register.ftl", own],
  "new-email": [
    "update-email.ftl",
    { ...own, profile: { attributesByName: { email: { value: EMAIL } } } },
  ],
  profile: ["login-update-profile.ftl", about("maya")],
  remove: ["delete-credential.ftl", { credentialLabel: "iPhone" }],
  terms: ["terms.ftl", terms],
  info: ["info.ftl", { messageHeader: undefined, ...says("success", "accountUpdatedTitle") }],
  "sign-out": ["logout-confirm.ftl"],
  "signed-out": ["info.ftl", { messageHeader: undefined, ...says("info", "successLogout") }],
  delete: ["delete-account-confirm.ftl", { triggered_from_aia: true }],
  deleted: [
    "info.ftl",
    { messageHeader: undefined, ...says("success", "userDeletedSuccessfully") },
  ],

  link: [
    "login-idp-link-confirm.ftl",
    {
      idpDisplayName: "GitHub",
      ...says("error", "federatedIdentityConfirmLinkMessage", "email", EMAIL),
    },
  ],
  "link-name": [
    "login-idp-link-confirm.ftl",
    {
      idpDisplayName: "GitHub",
      ...says("error", "federatedIdentityConfirmLinkMessage", "username", "maya"),
    },
  ],
  "link-replace": [
    "login-idp-link-confirm-override.ftl",
    {
      idpDisplayName: "GitHub",
      brokerContext: { username: "maya-chen" },
      ...says("error", "federatedIdentityConfirmOverrideMessage", "maya-old"),
    },
  ],
  welcome: ["idp-review-user-profile.ftl", about("mayachen")],
  error: ["error.ftl", says("error", "expiredActionTokenNoSessionMessage")],
  other: ["login-x509-info.ftl"],
};
const names = Object.keys(SCENES);

function scene() {
  const [pageId, sent, before] = SCENES[shown] ?? ["login.ftl"];
  const next = () => {
    const later = names.slice(names.indexOf(shown)).find((name) => SCENES[name]?.[0] !== pageId);
    location.assign(to(later ?? "sign-in"));
  };
  dropCode();
  before?.();
  window.addEventListener("submit", (event) => {
    if (event.defaultPrevented) return;
    event.preventDefault();
    window.setTimeout(next, 700);
  });
  return (
    <>
      {pageId === "account" ? (
        startAccount(sampleContext(language), () => sampleAccount(shown, next))
      ) : (
        <KcPage kcContext={sample(pageId, sent)} />
      )}
      {!bare && (
        <select
          aria-label="Scene"
          value={shown}
          onChange={(event) => location.assign(to(event.target.value))}
          className="fixed bottom-3 left-3 z-10 rounded-md border bg-raised px-2 py-1 text-caption text-ink-muted opacity-60 hover:opacity-100"
        >
          {names.map((name) => (
            <option key={name}>{name}</option>
          ))}
        </select>
      )}
    </>
  );
}

function sheet(range: string) {
  const [from = 0, count = names.length] = range.split(",").map(Number);
  document.getElementById("logo")?.remove();
  dropDrawn();
  return (
    <div className="flex flex-wrap gap-4 p-4">
      {names.slice(from, from + count).map((name) => (
        <figure key={name} className="m-0">
          <figcaption className="pb-1 text-caption text-ink-muted">{name}</figcaption>
          {/* oxlint-disable-next-line react/iframe-missing-sandbox -- each frame shows a page of this dev server itself */}
          <iframe
            title={name}
            src={`${to(name)}&bare=1`}
            className="h-[640px] w-[390px] rounded-lg border"
          />
        </figure>
      ))}
    </div>
  );
}

const range = query.get("sheet");
export const page = range === null ? scene() : sheet(range);
