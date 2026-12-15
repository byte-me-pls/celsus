/** The languages a translation can be made into, by the names their speakers use. */
export const languages = [
  { code: 'en', name: 'English', own: 'English' },
  { code: 'es', name: 'Spanish', own: 'Español' },
  { code: 'fr', name: 'French', own: 'Français' },
  { code: 'de', name: 'German', own: 'Deutsch' },
  { code: 'it', name: 'Italian', own: 'Italiano' },
  { code: 'pt', name: 'Portuguese', own: 'Português' },
  { code: 'nl', name: 'Dutch', own: 'Nederlands' },
  { code: 'pl', name: 'Polish', own: 'Polski' },
  { code: 'tr', name: 'Turkish', own: 'Türkçe' },
  { code: 'ru', name: 'Russian', own: 'Русский' },
  { code: 'uk', name: 'Ukrainian', own: 'Українська' },
  { code: 'el', name: 'Greek', own: 'Ελληνικά' },
  { code: 'ar', name: 'Arabic', own: 'العربية' },
  { code: 'hi', name: 'Hindi', own: 'हिन्दी' },
  { code: 'id', name: 'Indonesian', own: 'Bahasa Indonesia' },
  { code: 'vi', name: 'Vietnamese', own: 'Tiếng Việt' },
  { code: 'zh', name: 'Chinese', own: '中文' },
  { code: 'ja', name: 'Japanese', own: '日本語' },
  { code: 'ko', name: 'Korean', own: '한국어' },
] as const;

export type LanguageCode = (typeof languages)[number]['code'];

export function languageName(code: string): string {
  return languages.find((l) => l.code === code)?.name ?? code;
}
