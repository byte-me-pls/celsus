import { Directory, File, Paths } from 'expo-file-system';

import { EngineError, PdfBook } from './engine';

/** A PDF on the shelf. The file itself is kept in the app's own folder, under `books/`. */
export type Book = {
  id: string;
  title: string;
  /** The file's name inside `books/`. */
  file: string;
  pages: number;
  /** Characters the engine would send to be translated; counted the first time the book is looked at. */
  characters?: number;
  /** Which of the cloths in the theme the spine wears. */
  cloth: number;
  addedAt: number;
};

const shelf = () => new File(Paths.document, 'library.json');
const folder = () => new Directory(Paths.document, 'books');

/** The plain path the engine opens. */
export function pathOf(book: Book): string {
  return decodeURIComponent(new File(folder(), book.file).uri.replace(/^file:\/\//, ''));
}

export function loadBooks(): Book[] {
  const file = shelf();
  if (!file.exists) return [];
  try {
    const books = JSON.parse(file.textSync());
    return Array.isArray(books) ? books : [];
  } catch {
    return [];
  }
}

export function saveBooks(books: Book[]): void {
  shelf().writeSync(JSON.stringify(books));
}

/** "kafka_die-verwandlung.pdf" becomes "kafka die-verwandlung". */
function titleOf(name: string): string {
  return name.replace(/\.pdf$/i, '').replace(/_+/g, ' ').trim() || 'Untitled';
}

/**
 * Copy a picked PDF into the app's folder and have the engine open it. Throws, leaving nothing behind, if the
 * engine cannot read it.
 */
export function addBook(pickedUri: string, name: string, books: Book[]): Book {
  const id = `${Date.now().toString(36)}${Math.floor(Math.random() * 1e6).toString(36)}`;
  const dir = folder();
  if (!dir.exists) dir.create({ intermediates: true });
  const file = new File(dir, `${id}.pdf`);
  new File(pickedUri).copySync(file);
  const book: Book = { id, title: titleOf(name), file: `${id}.pdf`, pages: 0, cloth: books.length, addedAt: Date.now() };
  try {
    const pdf = PdfBook.open(pathOf(book));
    try {
      book.pages = pdf.pageCount();
    } finally {
      (pdf as PdfBook).uniffiDestroy();
    }
  } catch (error) {
    file.delete();
    throw error;
  }
  saveBooks([...books, book]);
  return book;
}

export function removeBook(book: Book, books: Book[]): Book[] {
  const file = new File(folder(), book.file);
  if (file.exists) file.delete();
  const rest = books.filter((b) => b.id !== book.id);
  saveBooks(rest);
  return rest;
}

/**
 * Count the characters the engine would translate, a few pages at a time so the screen keeps moving.
 * `stopped` is asked between batches; the count is dropped if it says yes.
 */
export async function countCharacters(book: Book, stopped: () => boolean): Promise<number | null> {
  const pdf = PdfBook.open(pathOf(book));
  try {
    let characters = 0;
    for (let page = 1; page <= book.pages; page++) {
      try {
        characters += Number(pdf.pageSummary(page).characters);
      } catch {
        // A page the engine cannot lay out has nothing to translate.
      }
      if (page % 4 === 0) {
        await new Promise<void>((resolve) => setTimeout(resolve, 0));
        if (stopped()) return null;
      }
    }
    return characters;
  } finally {
    (pdf as PdfBook).uniffiDestroy();
  }
}

/** What went wrong, in the engine's own words where it said any. */
export function explain(error: unknown): string {
  if (EngineError.instanceOf(error)) return error.inner.message;
  return error instanceof Error ? error.message : String(error);
}
