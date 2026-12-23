import { language } from "@documents/words";
import sheetsCoreEnUS from "@univerjs/preset-sheets-core/locales/en-US";
import { LocaleType } from "@univerjs/presets";

const LOCALES: Readonly<Record<string, [LocaleType, () => Promise<{ default: object }>]>> = {
  de: [LocaleType.DE_DE, () => import("@univerjs/preset-sheets-core/locales/de-DE")],
  es: [LocaleType.ES_ES, () => import("@univerjs/preset-sheets-core/locales/es-ES")],
  fr: [LocaleType.FR_FR, () => import("@univerjs/preset-sheets-core/locales/fr-FR")],
  it: [LocaleType.IT_IT, () => import("@univerjs/preset-sheets-core/locales/it-IT")],
  ja: [LocaleType.JA_JP, () => import("@univerjs/preset-sheets-core/locales/ja-JP")],
  ko: [LocaleType.KO_KR, () => import("@univerjs/preset-sheets-core/locales/ko-KR")],
  "zh-Hans": [LocaleType.ZH_CN, () => import("@univerjs/preset-sheets-core/locales/zh-CN")],
};

const choice = LOCALES[language()];
const words = await choice?.[1]().catch(console.error);

/** The words of the sheet library, in English where they could not load. */
export const LOCALE = words && choice ? choice[0] : LocaleType.EN_US;
export const WORDS = words ? words.default : sheetsCoreEnUS;
