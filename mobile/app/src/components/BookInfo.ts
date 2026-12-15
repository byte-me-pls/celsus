/** What the shelf, the folder and the search say about a book, worked out from what the store keeps. */
import { languageName } from '../languages';
import type { Book, Translation } from '../library';
import { colors } from '../theme';

/** The name notes stand under when they were given no folder. */
export const UNFILED = 'Notes';

export const folderOf = (book: Book): string => book.folder?.trim() || UNFILED;

export const isDone = (t: Translation): boolean => t.progress >= 100;

export const plural = (n: number, one: string, many: string): string => `${n.toLocaleString('en-US')} ${n === 1 ? one : many}`;

const percent = (t: Translation): number => Math.max(0, Math.min(99, Math.round(t.progress)));

/** The mark at the foot of a spine: "EN" for a finished translation, "EN 62" for one at 62%, "EN ES" for two. */
export function tagOf(book: Book): string {
  const all = book.translations;
  if (all.length === 0) return '';
  const code = (t: Translation) => t.language.toUpperCase();
  if (all.length === 1) return isDone(all[0]) ? code(all[0]) : `${code(all[0])} ${percent(all[0])}`;
  // A spine is too narrow for more than two codes.
  if (all.length === 2) return `${code(all[0])} ${code(all[1])}`;
  return `${code(all[0])} +${all.length - 1}`;
}

export type Mark = { label: string; color: string };

/** The chips of the book's sheet: what it was written in, then each translation and how far it has got. */
export function languageChips(book: Book): Mark[] {
  const chips: Mark[] = [];
  if (book.language) chips.push({ label: `${book.language} · original`, color: colors.ink2 });
  for (const t of book.translations) {
    chips.push(
      isDone(t)
        ? { label: `${languageName(t.language)} · done`, color: colors.done }
        : { label: `${languageName(t.language)} · ${percent(t)}%`, color: colors.ember },
    );
  }
  if (book.translations.length === 0) chips.push({ label: 'Not translated', color: colors.soft });
  return chips;
}

/** One short word for a row: the finished languages, else how far the furthest has got, else that there is none. */
export function statusOf(book: Book): Mark & { done: boolean } {
  const done = book.translations.filter(isDone);
  if (done.length > 0) return { label: done.map((t) => languageName(t.language)).join(', '), color: colors.done, done: true };
  if (book.translations.length > 0) {
    const furthest = Math.max(...book.translations.map(percent));
    return { label: `${furthest}%`, color: colors.ember, done: false };
  }
  return { label: 'Not translated', color: colors.soft, done: false };
}

export type NoteFolder = { folder: string; notes: Book[] };

/** The lecture notes, folder by folder, in the order the folders first appeared. */
export function foldersOf(books: Book[]): NoteFolder[] {
  const found = new Map<string, Book[]>();
  for (const book of books) {
    if (book.kind !== 'note') continue;
    const name = folderOf(book);
    const notes = found.get(name);
    if (notes) notes.push(book);
    else found.set(name, [book]);
  }
  return [...found].map(([folder, notes]) => ({ folder, notes }));
}

export function notesIn(books: Book[], folder: string): Book[] {
  return books.filter((b) => b.kind === 'note' && folderOf(b) === folder).sort((a, b) => a.addedAt - b.addedAt);
}

/** A note's title without its folder's name in front, which the folder's screen already shows. */
export function shortTitle(book: Book): string {
  const lead = `${folderOf(book)} · `;
  return book.title.startsWith(lead) && book.title.length > lead.length ? book.title.slice(lead.length) : book.title;
}

const binderColors = ['#7f93b8', '#c47d72', '#7fae93', '#b5a274', '#9d8bc0'] as const;

/** A binder keeps the colour of its label wherever it is shown, so it comes from the folder's name. */
export function binderColor(folder: string): string {
  let sum = 0;
  for (let i = 0; i < folder.length; i++) sum = (sum * 31 + folder.charCodeAt(i)) >>> 0;
  return binderColors[sum % binderColors.length];
}
