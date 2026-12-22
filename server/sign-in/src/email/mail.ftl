<#-- A mail is written once, in html/. Its file in text/ includes that one and gets its own layout. -->
<#import .main_template_name?keep_before("/") + "/template.ftl" as layout>

<#function moment>
<#return event.date?string("yyyy-MM-dd HH:mm zzz")>
</#function>

<#function wordsOf prefix name>
<#if !name?matches("[A-Za-z0-9_.-]+")><#return ""></#if>
<#local words = msg(prefix + name)>
<#if words == prefix + name><#return ""></#if>
<#return words>
</#function>

<#function wayText withKind plain>
<#local kind = wordsOf("kdsWay.", event.getDetail("credential_type")!"")>
<#if kind?has_content><#return msg(withKind, kind, moment(), event.ipAddress)></#if>
<#return msg(plain, moment(), event.ipAddress)>
</#function>

<#function setupText>
<#local steps = []>
<#list requiredActions![] as step>
<#local words = wordsOf("requiredAction.", step)>
<#if words?has_content && !steps?seq_contains(words)><#local steps = steps + [words]></#if>
</#list>
<#if steps?size gt 0><#return msg("kdsSetupText", realmName, steps?join(msg("kdsAnd")))></#if>
<#return msg("kdsSetupPlainText", realmName)>
</#function>
