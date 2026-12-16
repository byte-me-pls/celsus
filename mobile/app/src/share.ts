/** Sending a translated PDF out of the app: to Files, to mail, to another reader. */
import { File, Paths } from 'expo-file-system';
import * as Sharing from 'expo-sharing';

import { languageName } from './languages';
import { type Book, pathIn } from './library';

/**
 * Share the translation of `book` into `language`. It goes out under the book's title and the language, not
 * under the name it is kept by. Says why when it cannot.
 */
export async function shareTranslation(book: Book, language: string): Promise<string | null> {
  const translation = book.translations.find((t) => t.language === language);
  if (!translation?.file) return 'There is no translated file yet.';
  if (!(await Sharing.isAvailableAsync())) return 'This phone offers nowhere to send the file.';
  const kept = new File(`file://${pathIn(translation.file)}`);
  if (!kept.exists) return 'The translated file is missing.';
  const title = book.title.replace(/[\\/:*?"<>|\u0000-\u001f]/g, ' ').replace(/\s+/g, ' ').trim().slice(0, 80) || 'Translation';
  const named = new File(Paths.cache, `${title} (${languageName(language)}).pdf`);
  try {
    if (named.exists) named.delete();
    kept.copy(named);
    await Sharing.shareAsync(named.uri, { mimeType: 'application/pdf', UTI: 'com.adobe.pdf', dialogTitle: `Share ${title}` });
    return null;
  } catch (error) {
    return error instanceof Error ? error.message : String(error);
  }
}
