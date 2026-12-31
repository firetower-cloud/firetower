/**
 * What TinyASR can hear, and which download it takes to hear it.
 *
 * The models are **bundles, not languages**: `en-es-it-pt` is one file that
 * understands all four, and there are about forty files for seventy-five
 * languages. So the person picks a *language* and the download is whichever
 * bundle covers it — and a few bundles cover the same one (Persian is in both
 * `fa` and `en-fa`), in which case the smallest wins.
 *
 * Sizes are the gzipped files in `dkaraush/tinyasr`'s `models/` directory, in
 * MiB. They are what is downloaded, so they are what the screens quote.
 *
 * `id` is the file's name without `.tzf.gz`; keep it exactly, it is the URL.
 */
export type Bundle = { id: string; sizeMib: number; languages: string[] };

export const BUNDLES: Bundle[] = [
  { id: "am", sizeMib: 35.0, languages: ["Amharic"] },
  { id: "ar", sizeMib: 29.8, languages: ["Arabic"] },
  { id: "be", sizeMib: 35.1, languages: ["Belarusian"] },
  { id: "bg-sr-hr-bs-sl-mk", sizeMib: 35.1, languages: ["Bulgarian", "Serbian", "Croatian", "Bosnian", "Slovenian", "Macedonian"] },
  { id: "bn", sizeMib: 34.2, languages: ["Bengali"] },
  { id: "el", sizeMib: 34.2, languages: ["Greek"] },
  { id: "en-es-it-pt", sizeMib: 30.7, languages: ["English", "Spanish", "Italian", "Portuguese"] },
  { id: "en-fa", sizeMib: 28.7, languages: ["English", "Persian"] },
  { id: "en-km", sizeMib: 28.7, languages: ["English", "Khmer"] },
  { id: "en-ru-uk", sizeMib: 31.9, languages: ["English", "Russian", "Ukrainian"] },
  { id: "fa", sizeMib: 34.2, languages: ["Persian"] },
  { id: "fr-de", sizeMib: 30.8, languages: ["French", "German"] },
  { id: "gu-bn-pa-si-or-as", sizeMib: 36.5, languages: ["Gujarati", "Bengali", "Punjabi", "Sinhala", "Odia", "Assamese"] },
  { id: "he", sizeMib: 36.0, languages: ["Hebrew"] },
  { id: "hi-mr-ur", sizeMib: 30.4, languages: ["Hindi", "Marathi", "Urdu"] },
  { id: "hu-fi-et", sizeMib: 36.0, languages: ["Hungarian", "Finnish", "Estonian"] },
  { id: "id-ms", sizeMib: 29.9, languages: ["Indonesian", "Malay"] },
  { id: "ja", sizeMib: 37.0, languages: ["Japanese"] },
  { id: "ka-hy", sizeMib: 35.1, languages: ["Georgian", "Armenian"] },
  { id: "kk-ky", sizeMib: 36.0, languages: ["Kazakh", "Kyrgyz"] },
  { id: "ko", sizeMib: 36.0, languages: ["Korean"] },
  { id: "ku", sizeMib: 35.1, languages: ["Kurdish"] },
  { id: "lt-lv", sizeMib: 35.1, languages: ["Lithuanian", "Latvian"] },
  { id: "mn", sizeMib: 35.0, languages: ["Mongolian"] },
  { id: "my", sizeMib: 34.2, languages: ["Burmese"] },
  { id: "nl-sv-no-da-is-af", sizeMib: 36.5, languages: ["Dutch", "Swedish", "Norwegian", "Danish", "Icelandic", "Afrikaans"] },
  { id: "pl-cs-sk", sizeMib: 30.3, languages: ["Polish", "Czech", "Slovak"] },
  { id: "ro-sq", sizeMib: 35.1, languages: ["Romanian", "Albanian"] },
  { id: "ta-te-kn-ml", sizeMib: 37.0, languages: ["Tamil", "Telugu", "Kannada", "Malayalam"] },
  { id: "tg", sizeMib: 35.0, languages: ["Tajik"] },
  { id: "th-lo", sizeMib: 35.1, languages: ["Thai", "Lao"] },
  { id: "tk", sizeMib: 35.1, languages: ["Turkmen"] },
  { id: "tr-az", sizeMib: 29.9, languages: ["Turkish", "Azerbaijani"] },
  { id: "tt-ba", sizeMib: 36.0, languages: ["Tatar", "Bashkir"] },
  { id: "uz", sizeMib: 32.6, languages: ["Uzbek"] },
  { id: "vi", sizeMib: 35.1, languages: ["Vietnamese"] },
  { id: "yue", sizeMib: 37.9, languages: ["Cantonese"] },
  { id: "zh", sizeMib: 35.5, languages: ["Chinese"] },
];

/** Every language, once, alphabetical — what the picker lists. */
export const LANGUAGES: string[] = [...new Set(BUNDLES.flatMap((b) => b.languages))].sort((a, b) => a.localeCompare(b));

/** The bundle to download for a language: the smallest that covers it. */
export function bundleFor(language: string): Bundle | undefined {
  return BUNDLES.filter((b) => b.languages.includes(language)).sort((a, b) => a.sizeMib - b.sizeMib)[0];
}

/** What else the same download understands, so nobody is surprised it is bigger than one language. */
export function alsoCovers(language: string): string[] {
  return (bundleFor(language)?.languages ?? []).filter((l) => l !== language);
}

/** BCP 47 prefix → language, for the languages a browser reports. */
const BY_CODE: Record<string, string> = {
  en: "English", es: "Spanish", it: "Italian", pt: "Portuguese", fr: "French", de: "German", ru: "Russian",
  uk: "Ukrainian", pl: "Polish", cs: "Czech", sk: "Slovak", nl: "Dutch", sv: "Swedish", nb: "Norwegian",
  no: "Norwegian", da: "Danish", is: "Icelandic", af: "Afrikaans", fi: "Finnish", hu: "Hungarian", et: "Estonian",
  ro: "Romanian", sq: "Albanian", el: "Greek", tr: "Turkish", az: "Azerbaijani", ar: "Arabic", he: "Hebrew",
  fa: "Persian", hi: "Hindi", mr: "Marathi", ur: "Urdu", bn: "Bengali", ta: "Tamil", te: "Telugu", kn: "Kannada",
  ml: "Malayalam", th: "Thai", vi: "Vietnamese", id: "Indonesian", ms: "Malay", ja: "Japanese", ko: "Korean",
  zh: "Chinese", yue: "Cantonese", bg: "Bulgarian", sr: "Serbian", hr: "Croatian", bs: "Bosnian", sl: "Slovenian",
  mk: "Macedonian", lt: "Lithuanian", lv: "Latvian", ka: "Georgian", hy: "Armenian", kk: "Kazakh", ky: "Kyrgyz",
};

/** The language the system is set to, if the model has it; otherwise English. */
export function guessLanguage(tag: string = typeof navigator === "undefined" ? "en" : navigator.language): string {
  const found = BY_CODE[tag.toLowerCase().split("-")[0] ?? ""];
  return found && bundleFor(found) ? found : "English";
}
