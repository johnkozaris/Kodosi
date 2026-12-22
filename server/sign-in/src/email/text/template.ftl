<#ftl output_format="plainText">
<#macro message title text="" when="" action="" link="" note="" code="">
${title}
<#list [code, text, link, note] as part>
<#if part?has_content>

${part}
</#if>
</#list>
</#macro>
