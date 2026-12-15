import { type ReactNode, createContext, useCallback, useContext, useMemo, useRef, useState } from 'react';
import * as DocumentPicker from 'expo-document-picker';

import { type Book, addBook, explain, loadBooks, readJson, removeBook, saveBooks, writeJson } from './library';
import { type ReaderPrefs, defaultReaderPrefs } from './readerPrefs';
import { type Job, sampleBooks, sampleJobs } from './sample';

/** What the reader has chosen. Kept in `settings.json` on the phone. */
export type Settings = {
  /** The welcome screen has been seen. */
  welcomed: boolean;
  /** Show the made-up sample library beside the reader's own books. */
  sample: boolean;
  /** Language code translations are made into unless another is picked. */
  target: string;
  /** Asked for; nothing is synced yet. */
  sync: boolean;
  reader: ReaderPrefs;
};

// The sample library starts switched on, so the app has something to show before any PDF is added; Account
// switches it off.
const defaults: Settings = { welcomed: false, sample: true, target: 'en', sync: false, reader: defaultReaderPrefs };

type Store = {
  /** The reader's own books, then the sample ones while those are on. */
  books: Book[];
  /** Translations running or done. Only sample ones exist until translating is built. */
  jobs: Job[];
  settings: Settings;
  set: (patch: Partial<Settings>) => void;
  /** Ask for a PDF and put it on the shelf. Resolves to the book, or null if none was added. */
  addPdf: () => Promise<Book | null>;
  remove: (book: Book) => void;
  /** Change what is kept about one of the reader's own books (sample books are left alone). */
  update: (id: string, patch: Partial<Book>) => void;
  /** Why the last thing asked for did not happen, to show once. */
  problem: string | null;
  clearProblem: () => void;
};

const Context = createContext<Store | null>(null);

export function StoreProvider({ children }: { children: ReactNode }) {
  const [own, setOwn] = useState<Book[]>(loadBooks);
  const [settings, setSettings] = useState<Settings>(() => {
    const saved = readJson<Partial<Settings>>('settings.json', {});
    return { ...defaults, ...saved, reader: { ...defaultReaderPrefs, ...saved.reader } };
  });
  const [problem, setProblem] = useState<string | null>(null);
  const adding = useRef(false);

  const set = useCallback((patch: Partial<Settings>) => {
    setSettings((now) => {
      const next = { ...now, ...patch };
      writeJson('settings.json', next);
      return next;
    });
  }, []);

  const addPdf = useCallback(async () => {
    if (adding.current) return null;
    adding.current = true;
    setProblem(null);
    try {
      const result = await DocumentPicker.getDocumentAsync({ type: 'application/pdf', copyToCacheDirectory: true });
      if (result.canceled) return null;
      const file = result.assets[0];
      const book = addBook(file.uri, file.name, loadBooks());
      setOwn(loadBooks());
      return book;
    } catch (error) {
      setProblem(`That file could not be added. ${explain(error)}`);
      return null;
    } finally {
      adding.current = false;
    }
  }, []);

  const remove = useCallback((book: Book) => {
    if (book.sample) return;
    setOwn((now) => removeBook(book, now));
  }, []);

  const update = useCallback((id: string, patch: Partial<Book>) => {
    setOwn((now) => {
      if (!now.some((b) => b.id === id)) return now;
      const next = now.map((b) => (b.id === id ? { ...b, ...patch } : b));
      saveBooks(next);
      return next;
    });
  }, []);

  const clearProblem = useCallback(() => setProblem(null), []);

  const store = useMemo<Store>(
    () => ({
      books: settings.sample ? [...own, ...sampleBooks] : own,
      jobs: settings.sample ? sampleJobs : [],
      settings,
      set,
      addPdf,
      remove,
      update,
      problem,
      clearProblem,
    }),
    [own, settings, set, addPdf, remove, update, problem, clearProblem],
  );

  return <Context.Provider value={store}>{children}</Context.Provider>;
}

export function useStore(): Store {
  const store = useContext(Context);
  if (!store) throw new Error('useStore outside StoreProvider');
  return store;
}
