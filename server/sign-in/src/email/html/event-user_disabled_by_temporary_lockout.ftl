<#include "../mail.ftl">
<@layout.message title=subject text=msg("kdsTemporaryLockoutText", moment()) when=moment() note=msg("kdsLockoutNote") />
