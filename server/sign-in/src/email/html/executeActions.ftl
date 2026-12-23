<#include "../mail.ftl">
<@layout.message title=subject text=setupText() action=msg("kdsSetupAction") link=link note=msg("kdsSetupNote", linkExpirationFormatter(linkExpiration)) />
