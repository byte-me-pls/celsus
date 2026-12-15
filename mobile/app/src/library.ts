import { Directory, File, Paths } from 'expo-file-system';

import { EngineError, PdfBook } from './engine';

/** How far a translation into one language has got. */
export type Translation = {
  language: string;
  /** 0 to 100. */
  progress: number;
  /** The translated PDF's name inside `books/`, once there is one. */
  file?: string;
};

/** A PDF on the shelf. The file itself is kept in the app's own folder, under `books/`. */
export type Book = {
  id: string;
  title: string;
  author?: string;
  /** A book stands on the shelf by itself; a lecture note is kept in a folder with others. */
  kind: 'book' | 'note';
  /** For a note: the folder it is in, such as a course. */
  folder?: string;
  /** The language it was written in, as an English name, where known. */
  language?: string;
  /** The file's name inside `books/`. Empty for a sample book, which has no file. */
  file: string;
  pages: number;
  /** Characters the engine would send to be translated; counted the first time the book is looked at. */
  characters?: number;
  translations: Translation[];
  /** The page the reader was left on, 1 for the first. */
  page?: number;
  /** Which of the cloths in the theme the spine wears. */
  cloth: number;
  addedAt: number;
  /** One of the made-up books shown to look around the app; nothing about it is real. */
  sample?: true;
};

const shelf = () => new File(Paths.document, 'library.json');
const folder = () => new Directory(Paths.document, 'books');

/** The plain path of a file inside `books/`, as the engine takes it. */
export function pathIn(name: string): string {
  return decodeURIComponent(new File(folder(), name).uri.replace(/^file:\/\//, ''));
}

/** The plain path the engine opens. */
export function pathOf(book: Book): string {
  return pathIn(book.file);
}

/** The names a book's translation into `language` is kept under: the PDF, and the translations themselves. */
export function translationFiles(book: Book, language: string): { pdf: string; kept: string } {
  const safe = language.replace(/[^A-Za-z0-9-]/g, '');
  return { pdf: `${book.id}.${safe}.pdf`, kept: `${book.id}.${safe}.json` };
}

export function loadBooks(): Book[] {
  const file = shelf();
  if (!file.exists) return [];
  try {
    const books = JSON.parse(file.textSync());
    if (!Array.isArray(books)) return [];
    // Books saved before these fields existed.
    return books.map((b) => ({ kind: 'book', translations: [], ...b }));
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
  const book: Book = {
    id,
    title: titleOf(name),
    kind: 'book',
    file: `${id}.pdf`,
    pages: 0,
    translations: [],
    cloth: books.length,
    addedAt: Date.now(),
  };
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
  // Its translations go with it.
  for (const t of book.translations) {
    for (const name of Object.values(translationFiles(book, t.language))) {
      const kept = new File(folder(), name);
      if (kept.exists) kept.delete();
    }
  }
  const rest = books.filter((b) => b.id !== book.id);
  saveBooks(rest);
  return rest;
}

/**
 * Open a book's PDF in the engine, or its translation when `translation` names that file. The caller closes it
 * with `uniffiDestroy()`. A sample book has none.
 */
export function openPdf(book: Book, translation?: string): PdfBook {
  if (book.sample) throw new Error('A sample book has no file to open.');
  return PdfBook.open(translation ? pathIn(translation) : pathOf(book)) as PdfBook;
}

/** Read a small JSON file kept beside the library, or `fallback` if it is missing or broken. */
export function readJson<T>(name: string, fallback: T): T {
  const file = new File(Paths.document, name);
  if (!file.exists) return fallback;
  try {
    return JSON.parse(file.textSync()) as T;
  } catch {
    return fallback;
  }
}

export function writeJson(name: string, value: unknown): void {
  new File(Paths.document, name).writeSync(JSON.stringify(value));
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
