package com.kodosi.mobile

import android.app.LocaleManager
import android.content.Context
import android.icu.util.ULocale
import android.os.LocaleList
import android.text.format.DateFormat
import java.util.Locale

object AppLanguage {
    /** The phone names a country too, which the pages of the notes and the documents do not know. */
    fun tag(context: Context): String {
        val locale = ULocale.addLikelySubtags(ULocale.forLocale(context.resources.configuration.locales[0]))
        return if (locale.language == "zh") "zh-${locale.script}" else locale.language
    }

    /** How this person writes dates, for a page: with the country and the clock of the phone. */
    fun dates(context: Context): String {
        val clock = if (DateFormat.is24HourFormat(context)) "h23" else "h12"
        val locale = context.resources.configuration.locales[0]
        return Locale.Builder().setLocale(locale).setUnicodeLocaleKeyword("hc", clock).build().toLanguageTag()
    }

    fun selected(context: Context): String =
        context.getSystemService(LocaleManager::class.java).applicationLocales[0]?.toLanguageTag().orEmpty()

    fun choose(context: Context, language: String) {
        context.getSystemService(LocaleManager::class.java).applicationLocales = LocaleList.forLanguageTags(language)
    }
}
