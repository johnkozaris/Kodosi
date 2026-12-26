package com.kodosi.mobile

import android.app.LocaleManager
import android.content.Context
import android.icu.util.ULocale
import android.os.LocaleList

object AppLanguage {
    /** The phone names a country too, which the pages of the notes and the documents do not know. */
    fun tag(context: Context): String {
        val locale = ULocale.addLikelySubtags(ULocale.forLocale(context.resources.configuration.locales[0]))
        return if (locale.language == "zh") "zh-${locale.script}" else locale.language
    }

    fun selected(context: Context): String =
        context.getSystemService(LocaleManager::class.java).applicationLocales[0]?.toLanguageTag().orEmpty()

    fun choose(context: Context, language: String) {
        context.getSystemService(LocaleManager::class.java).applicationLocales = LocaleList.forLanguageTags(language)
    }
}
