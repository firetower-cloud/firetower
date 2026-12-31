/**
 * What TinyASR can hear, and which download it takes to hear it.
 *
 * The models are **bundles, not languages**: `en-ru-uk` is one file that
 * understands English, Russian and Ukrainian, and there are about forty files
 * for seventy-five languages. So the person picks a *language* and the download
 * is whichever bundle covers it.
 *
 * **Which bundle offers which language is the library's own table**, read from
 * its reference page (`web/index.html`, `MODELS`) rather than worked out from
 * the file names. That matters in one place: English is offered by `en-ru-uk`
 * and by nothing else. `en-es-it-pt` and `fr-de` can write an English word said
 * inside their own language, but they are not English models, and `en-fa` — a
 * file that is still published — is not the one the library points Persian or
 * English at. Choosing the "smallest file with `en` in its name" put an
 * English speaker on a Khmer model.
 *
 * `code` is what a session is opened with: BCP 47 for most, and the library's
 * own spelling for the few that need a script or a variant (`zh-Hans`,
 * `sr_latn`, `no-Bokmål`).
 *
 * Sizes are the gzipped files on Hugging Face, in MiB: what is downloaded, so
 * what the screens quote. `id` is the file's name without `.tzf.gz`; keep it
 * exactly, it is the URL.
 */
export type Language = { name: string; code: string };
export type Bundle = { id: string; sizeMib: number; languages: Language[] };

const L = (name: string, code: string): Language => ({ name, code });

export const BUNDLES: Bundle[] = [
  { id: "en-ru-uk", sizeMib: 31.9, languages: [L("English", "en"), L("Russian", "ru"), L("Ukrainian", "uk")] },
  { id: "en-es-it-pt", sizeMib: 30.7, languages: [L("Spanish", "es"), L("Italian", "it"), L("Portuguese", "pt")] },
  { id: "fr-de", sizeMib: 30.8, languages: [L("French", "fr"), L("German", "de")] },
  { id: "uz", sizeMib: 32.6, languages: [L("Uzbek (Latin)", "uz-Latn"), L("Uzbek (Cyrillic)", "uz-Cyrl")] },
  { id: "fa", sizeMib: 34.2, languages: [L("Persian", "fa")] },
  { id: "en-km", sizeMib: 28.7, languages: [L("Khmer", "km")] },
  { id: "ar", sizeMib: 29.8, languages: [L("Arabic", "ar")] },
  { id: "id-ms", sizeMib: 29.9, languages: [L("Indonesian", "id"), L("Malay", "ms")] },
  { id: "zh", sizeMib: 35.5, languages: [L("Chinese (Simplified)", "zh-Hans"), L("Chinese (Traditional)", "zh-Hant")] },
  { id: "tr-az", sizeMib: 29.9, languages: [L("Turkish", "tr"), L("Azerbaijani", "az")] },
  { id: "hi-mr-ur", sizeMib: 30.4, languages: [L("Hindi", "hi"), L("Marathi", "mr"), L("Urdu", "ur")] },
  { id: "pl-cs-sk", sizeMib: 30.3, languages: [L("Polish", "pl"), L("Czech", "cs"), L("Slovak", "sk")] },
  {
    id: "bg-sr-hr-bs-sl-mk",
    sizeMib: 35.1,
    languages: [
      L("Bulgarian", "bg"),
      L("Serbian (Cyrillic)", "sr"),
      L("Serbian (Latin)", "sr_latn"),
      L("Croatian", "hr"),
      L("Bosnian", "bs"),
      L("Slovenian", "sl"),
      L("Macedonian", "mk"),
    ],
  },
  { id: "ko", sizeMib: 36.0, languages: [L("Korean", "ko")] },
  { id: "vi", sizeMib: 35.1, languages: [L("Vietnamese", "vi")] },
  {
    id: "nl-sv-no-da-is-af",
    sizeMib: 36.5,
    languages: [
      L("Dutch", "nl"),
      L("Swedish", "sv"),
      L("Norwegian (Bokmål)", "no-Bokmål"),
      L("Norwegian (Nynorsk)", "no-Nynorsk"),
      L("Danish", "da"),
      L("Icelandic", "is"),
      L("Afrikaans", "af"),
    ],
  },
  { id: "ja", sizeMib: 37.0, languages: [L("Japanese", "ja")] },
  { id: "he", sizeMib: 36.0, languages: [L("Hebrew", "he")] },
  { id: "kk-ky", sizeMib: 36.0, languages: [L("Kazakh", "kk"), L("Kyrgyz", "ky")] },
  { id: "th-lo", sizeMib: 35.1, languages: [L("Thai", "th"), L("Lao", "lo")] },
  { id: "my", sizeMib: 34.2, languages: [L("Burmese", "my")] },
  {
    id: "gu-bn-pa-si-or-as",
    sizeMib: 36.5,
    languages: [L("Gujarati", "gu"), L("Bengali", "bn"), L("Punjabi", "pa"), L("Sinhala", "si"), L("Odia", "or"), L("Assamese", "as")],
  },
  { id: "bn", sizeMib: 34.2, languages: [L("Bengali", "bn")] },
  { id: "ta-te-kn-ml", sizeMib: 37.0, languages: [L("Tamil", "ta"), L("Telugu", "te"), L("Kannada", "kn"), L("Malayalam", "ml")] },
  { id: "hu-fi-et", sizeMib: 36.0, languages: [L("Hungarian", "hu"), L("Finnish", "fi"), L("Estonian", "et")] },
  { id: "ro-sq", sizeMib: 35.1, languages: [L("Romanian", "ro"), L("Albanian", "sq")] },
  { id: "el", sizeMib: 34.2, languages: [L("Greek", "el")] },
  { id: "ka-hy", sizeMib: 35.1, languages: [L("Georgian", "ka"), L("Armenian", "hy")] },
  { id: "yue", sizeMib: 37.9, languages: [L("Cantonese", "yue")] },
  { id: "lt-lv", sizeMib: 35.1, languages: [L("Lithuanian", "lt"), L("Latvian", "lv")] },
  { id: "ku", sizeMib: 35.1, languages: [L("Kurdish (Kurmanji)", "ku-Kurmanji"), L("Kurdish (Sorani)", "ku-Sorani")] },
  { id: "tt-ba", sizeMib: 36.0, languages: [L("Tatar", "tt"), L("Bashkir", "ba")] },
  { id: "mn", sizeMib: 35.0, languages: [L("Mongolian", "mn")] },
  { id: "tg", sizeMib: 35.0, languages: [L("Tajik", "tg")] },
  { id: "tk", sizeMib: 35.1, languages: [L("Turkmen", "tk")] },
  { id: "am", sizeMib: 35.0, languages: [L("Amharic", "am")] },
  { id: "be", sizeMib: 35.1, languages: [L("Belarusian", "be")] },
];

/** Every language, once, alphabetical — what the picker lists. */
export const LANGUAGES: string[] = [...new Set(BUNDLES.flatMap((b) => b.languages.map((l) => l.name)))].sort((a, b) =>
  a.localeCompare(b),
);

/** The bundles that offer a language, smallest first. Bengali is in two. */
function offering(language: string): Bundle[] {
  return BUNDLES.filter((b) => b.languages.some((l) => l.name === language)).sort((a, b) => a.sizeMib - b.sizeMib);
}

/** The bundle to download for a language: the smallest that offers it. */
export function bundleFor(language: string): Bundle | undefined {
  return offering(language)[0];
}

/** The code a session is opened with for this language. */
export function codeFor(language: string): string | undefined {
  return bundleFor(language)?.languages.find((l) => l.name === language)?.code;
}

/** What else the same download understands, so nobody is surprised it is bigger than one language. */
export function alsoCovers(language: string): string[] {
  return (bundleFor(language)?.languages ?? []).map((l) => l.name).filter((n) => n !== language);
}

/** A browser's tag where the library's code differs from the bare language. */
const VARIANT: Record<string, string> = {
  zh: "Chinese (Simplified)",
  "zh-tw": "Chinese (Traditional)",
  "zh-hk": "Chinese (Traditional)",
  nb: "Norwegian (Bokmål)",
  no: "Norwegian (Bokmål)",
  nn: "Norwegian (Nynorsk)",
  sr: "Serbian (Cyrillic)",
  uz: "Uzbek (Latin)",
  ku: "Kurdish (Kurmanji)",
};

/** The language the system is set to, if the model has it; otherwise English. */
export function guessLanguage(tag: string = typeof navigator === "undefined" ? "en" : navigator.language): string {
  const t = tag.toLowerCase();
  const prefix = t.split("-")[0] ?? "";
  const named = VARIANT[t] ?? VARIANT[prefix];
  if (named) return named;
  const found = BUNDLES.flatMap((b) => b.languages).find((l) => l.code === prefix);
  return found?.name ?? "English";
}
