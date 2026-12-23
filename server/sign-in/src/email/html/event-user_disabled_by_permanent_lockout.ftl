<#include "../mail.ftl">
<@layout.message title=subject text=msg("kdsPermanentLockoutText", moment()) when=moment() note=msg("kdsPermanentLockoutNote") />
