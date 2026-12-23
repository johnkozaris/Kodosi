import { i18nBuilder } from "keycloakify/login";
import DefaultPage from "keycloakify/login/DefaultPage";
import type { TemplateProps } from "keycloakify/login/TemplateProps";
import UserProfileFormFields from "keycloakify/login/UserProfileFormFields";

import type { KcContext } from "../KcContext";
import { Stage } from "../stage";

// These pages say Keycloak's words, which Keycloakify has in every language but Korean.
const { useI18n, ofTypeI18n } = i18nBuilder
  .withExtraLanguages({ ko: { label: "한국어", getMessages: () => import("../ko") } })
  .build();

function Frame({
  kcContext,
  headerNode,
  infoNode,
  socialProvidersNode,
  documentTitle,
  displayMessage = true,
  displayInfo,
  children,
}: TemplateProps<KcContext, typeof ofTypeI18n>) {
  return (
    <Stage
      tab={documentTitle}
      title={headerNode}
      quiet={!displayMessage}
      warns={!kcContext.isAppInitiatedAction}
      wide
      below={
        (socialProvidersNode || (displayInfo && infoNode)) && (
          <div className="plain-page w-full text-center">
            {socialProvidersNode}
            {displayInfo && infoNode}
          </div>
        )
      }
    >
      <div className="plain-page px-5 py-5">{children}</div>
    </Stage>
  );
}

export default function Other(kcContext: Parameters<typeof DefaultPage>[0]["kcContext"]) {
  const { i18n } = useI18n({ kcContext });
  return (
    <DefaultPage
      kcContext={kcContext}
      i18n={i18n}
      classes={{}}
      Template={Frame}
      doUseDefaultCss={false}
      UserProfileFormFields={UserProfileFormFields}
      doMakeUserConfirmPassword
    />
  );
}
