import { i18nBuilder } from "keycloakify/login";
import DefaultPage from "keycloakify/login/DefaultPage";
import type { TemplateProps } from "keycloakify/login/TemplateProps";
import UserProfileFormFields from "keycloakify/login/UserProfileFormFields";

import type { KcContext } from "../KcContext";
import { Stage } from "../stage";

const { useI18n: useOwnWords, ofTypeI18n } = i18nBuilder.build();
type OwnWords = typeof ofTypeI18n;

function Frame({
  kcContext,
  headerNode,
  infoNode,
  socialProvidersNode,
  documentTitle,
  displayMessage = true,
  displayInfo,
  children,
}: TemplateProps<KcContext, OwnWords>) {
  return (
    <Stage
      kcContext={kcContext}
      {...(documentTitle ? { tab: documentTitle } : {})}
      title={headerNode}
      quiet={!displayMessage}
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

export default function Other({
  kcContext,
}: {
  kcContext: Exclude<
    KcContext,
    {
      pageId:
        | "turnstile-form.ftl"
        | "turnstile-registration-form.ftl"
        | "kodosi-email.ftl"
        | "kodosi-code.ftl";
    }
  >;
}) {
  const { i18n: own } = useOwnWords({ kcContext });
  return (
    <DefaultPage
      kcContext={kcContext}
      i18n={own}
      classes={{}}
      Template={Frame}
      doUseDefaultCss={false}
      UserProfileFormFields={UserProfileFormFields}
      doMakeUserConfirmPassword
    />
  );
}
