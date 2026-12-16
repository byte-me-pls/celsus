import { type ReactNode, createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import * as DocumentPicker from 'expo-document-picker';
import { PermissionsAndroid, Platform } from 'react-native';
import { keepGoing, letGo } from './keepalive';

import { type Progress, Stage, Translation } from './engine';
import { spareFonts, systemFonts } from './fonts';
import {
  type Book,
  addBook,
  explain,
  loadBooks,
  pathIn,
  pathOf,
  readJson,
  removeBook,
  saveBooks,
  translationFiles,
  writeJson,
} from './library';
import { forgetPictures } from './pictures';
import { chooseProvider } from './provider';
import {
  type Account,
  type Allowance,
  allowance as askAllowance,
  deleteAccount as deleteAtService,
  signOut as leaveService,
  signedIn,
} from './service';
import { type ReaderPrefs, defaultReaderPrefs } from './readerPrefs';
import { haveReadingModels, readingModels } from './reading';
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
  /** Translations running, stopped or done: the reader's own, then the sample ones while those are on. */
  jobs: Job[];
  /**
   * Translate a book into a language, or go on with a translation that was stopped: what was translated
   * before is kept and not asked for again. Resolves to whether it started; `problem` says why not.
   */
  translate: (book: Book, language: string) => Promise<boolean>;
  /** Stop a running translation after the request that is under way. */
  pause: (jobId: string) => void;
  /** Who is signed in to Celsus's service; undefined until the phone's storage has answered. */
  account: Account | null | undefined;
  /** What the signed-in reader has left; null when not known. */
  allowance: Allowance | null;
  /** Ask again who is signed in and what they have left, as after signing in or a translation. */
  refreshAccount: () => void;
  signOut: () => Promise<void>;
  /** Delete the account at the service; throws with why if it could not be. */
  deleteAccount: () => Promise<void>;
  settings: Settings;
  set: (patch: Partial<Settings>) => void;
  /** Ask for a PDF and put it on the shelf. Resolves to the book, or null if none was added. */
  addPdf: () => Promise<Book | null>;
  addMade: (uri: string, name: string) => Book | null;
  remove: (book: Book) => void;
  /** Change what is kept about one of the reader's own books (sample books are left alone). */
  update: (id: string, patch: Partial<Book>) => void;
  /** Why the last thing asked for did not happen, to show once. */
  problem: string | null;
  clearProblem: () => void;
};

const Context = createContext<Store | null>(null);

/** How often a running translation is asked how far it is, in milliseconds. */
const TICK = 600;

/** What it means that the account has no credit left, for whoever translates. */
const noCredit: Record<NonNullable<Job['via']>, string> = {
  own: 'The account of your own key has no credit left.',
  service: 'No pages left. Buy more under Plans, or wait for next month.',
  test: 'The test provider said there is no credit left.',
};

/** Whether a translation by Celsus's service stopped because its sign-in token ran out, which a new one mends. */
const tokenRanOut = (job: Job) => job.via === 'service' && job.state === 'failed' && /\b401\b/.test(job.problem ?? '');

/** A job as the engine's progress says it stands now. */
function advanced(job: Job, now: Progress): Job {
  const state: Job['state'] =
    now.stage === Stage.Done ? 'done' : now.stage === Stage.Stopped ? 'paused' : now.stage === Stage.Failed ? 'failed' : 'running';
  const next: Job = {
    ...job,
    page: now.pagesDone,
    pages: now.pages || job.pages,
    state,
    waiting: now.stage === Stage.Waiting ? now.waitSeconds : undefined,
    reading: now.stage === Stage.Reading ? { done: now.scansRead, of: now.scans } : undefined,
    scansUnread: now.scansUnread || undefined,
    problem: undefined,
  };
  if (state === 'running') return next;
  return {
    ...next,
    problem:
      state === 'failed'
        ? now.outOfCredit
          ? noCredit[job.via ?? 'own']
          : (now.problem ?? 'It could not go on.')
        : undefined,
    finishedAt: Date.now(),
    leftOriginal: now.blocksLeft || undefined,
    report: {
      translated: now.blocksTranslated,
      left: now.blocksLeft,
      blocks: now.left.map((b) => ({ page: b.page, why: b.why })),
      requests: now.requests,
      promptTokens: Number(now.promptTokens),
      completionTokens: Number(now.completionTokens),
    },
  };
}

/** The reader's own jobs as they were left. One that was running when the app closed is stopped now. */
function loadJobs(): Job[] {
  const saved = readJson<Job[]>('jobs.json', []);
  if (!Array.isArray(saved)) return [];
  return saved.map((job) => (job.state === 'running' ? { ...job, state: 'paused', waiting: undefined } : job));
}

export function StoreProvider({ children }: { children: ReactNode }) {
  const [own, setOwn] = useState<Book[]>(loadBooks);
  const [settings, setSettings] = useState<Settings>(() => {
    const saved = readJson<Partial<Settings>>('settings.json', {});
    return { ...defaults, ...saved, reader: { ...defaultReaderPrefs, ...saved.reader } };
  });
  const [problem, setProblem] = useState<string | null>(null);
  const adding = useRef(false);
  const [ownJobs, setOwnJobs] = useState<Job[]>(loadJobs);
  // The translations the engine is running, by job. They live outside the state: they are handles, not data.
  const running = useRef(new Map<string, Translation>());
  const starting = useRef(new Set<string>());
  // When each translation by Celsus's service was last started again for a new token, so that it is done once
  // and not over and over.
  const renewed = useRef(new Map<string, number>());
  const translateRef = useRef<((book: Book, language: string) => Promise<boolean>) | null>(null);
  const [ticking, setTicking] = useState(false);
  const [account, setAccount] = useState<Account | null | undefined>(undefined);
  const [left, setLeft] = useState<Allowance | null>(null);

  const refreshAccount = useCallback(() => {
    void (async () => {
      const who = await signedIn();
      setAccount(who);
      setLeft(who ? await askAllowance().catch(() => null) : null);
      // The sign-in may have ended while it was being asked about.
      if (who) setAccount(await signedIn());
    })();
  }, []);

  useEffect(refreshAccount, [refreshAccount]);

  const signOut = useCallback(async () => {
    await leaveService();
    setAccount(null);
    setLeft(null);
  }, []);

  const deleteAccount = useCallback(async () => {
    await deleteAtService();
    setAccount(null);
    setLeft(null);
  }, []);

  const changeJobs = useCallback((change: (jobs: Job[]) => Job[]) => {
    setOwnJobs((now) => {
      const next = change(now);
      if (next !== now) writeJson('jobs.json', next);
      return next;
    });
  }, []);

  /** Keep with the book how far its translation into `language` has got, and the file once there is one. */
  const noteTranslation = useCallback((bookId: string, language: string, progress: number, file?: string) => {
    setOwn((now) => {
      const book = now.find((b) => b.id === bookId);
      if (!book) return now;
      const was = book.translations.find((t) => t.language === language);
      const entry = { language, progress, file: file ?? was?.file };
      if (was && was.progress === entry.progress && was.file === entry.file) return now;
      const translations = [...book.translations.filter((t) => t.language !== language), entry];
      const next = now.map((b) => (b.id === bookId ? { ...b, translations } : b));
      saveBooks(next);
      return next;
    });
  }, []);

  const translate = useCallback(
    async (book: Book, language: string) => {
      if (book.sample) {
        setProblem('A sample book has no file behind it to translate.');
        return false;
      }
      const id = `${book.id}.${language}`;
      if (running.current.has(id) || starting.current.has(id)) return true;
      starting.current.add(id);
      setProblem(null);
      // The notification that shows a translation going on needs leave on Android 13 and later. Without it the
      // translation still goes on; only the notification is not shown.
      if (Platform.OS === 'android' && Number(Platform.Version) >= 33) {
        try {
          await PermissionsAndroid.request('android.permission.POST_NOTIFICATIONS' as never);
        } catch {
          // Asked again next time.
        }
      }
      try {
        const [chosen, spare] = await Promise.all([chooseProvider(), spareFonts()]);
        const files = translationFiles(book, language);
        const handle = Translation.start({
          source: pathOf(book),
          output: pathIn(files.pdf),
          kept: pathIn(files.kept),
          fonts: systemFonts,
          spareFonts: spare ?? undefined,
          to: language,
          title: book.title,
          provider: chosen.provider,
          readingModels: haveReadingModels() ? readingModels() : undefined,
        });
        running.current.set(id, handle as Translation);
        const job: Job = {
          id,
          bookId: book.id,
          title: book.title,
          language,
          page: 0,
          pages: book.pages,
          state: 'running',
          via: chosen.via,
        };
        changeJobs((now) => [job, ...now.filter((j) => j.id !== id)]);
        setTicking(true);
        return true;
      } catch (error) {
        setProblem(`The translation could not start. ${explain(error)}`);
        return false;
      } finally {
        starting.current.delete(id);
      }
    },
    [changeJobs],
  );

  translateRef.current = translate;

  const pause = useCallback((jobId: string) => running.current.get(jobId)?.stop(), []);

  // A translation by Celsus's service outlives the hour its sign-in token is good for; when it stops for that,
  // it goes on with a new one. What was translated is kept, so nothing is asked twice.
  useEffect(() => {
    for (const job of ownJobs) {
      if (!tokenRanOut(job)) continue;
      const last = renewed.current.get(job.id) ?? 0;
      if (Date.now() - last < 5 * 60_000) continue;
      renewed.current.set(job.id, Date.now());
      const book = own.find((b) => b.id === job.bookId);
      if (book) void translateRef.current?.(book, job.language);
    }
  }, [ownJobs, own]);

  // While anything is being translated, ask the engine how far it is.
  useEffect(() => {
    if (!ticking) return;
    const timer = setInterval(() => {
      const now = new Map<string, Progress>();
      for (const [id, handle] of running.current) now.set(id, handle.progress());
      changeJobs((was) => {
        let changed = false;
        const next = was.map((job) => {
          const progress = now.get(job.id);
          if (!progress) return job;
          const moved = advanced(job, progress);
          if (moved.state === 'running' && moved.page === job.page && moved.waiting === job.waiting && moved.pages === job.pages && moved.reading?.done === job.reading?.done && moved.reading?.of === job.reading?.of) {
            return job;
          }
          changed = true;
          return moved;
        });
        return changed ? next : was;
      });
      for (const [id, progress] of now) {
        const [bookId, language] = [id.slice(0, id.lastIndexOf('.')), id.slice(id.lastIndexOf('.') + 1)];
        const file = progress.written ? translationFiles({ id: bookId } as Book, language).pdf : undefined;
        const percent = progress.pages > 0 ? Math.round((progress.pagesDone / progress.pages) * 100) : 0;
        if (file || percent > 0) noteTranslation(bookId, language, percent, file);
        if (progress.stage !== Stage.Running && progress.stage !== Stage.Waiting && progress.stage !== Stage.Reading) {
          running.current.get(id)?.uniffiDestroy();
          running.current.delete(id);
        }
      }
      if (running.current.size === 0) {
        setTicking(false);
        // What is left changed with what was translated.
        refreshAccount();
      }
    }, TICK);
    return () => clearInterval(timer);
  }, [ticking, changeJobs, noteTranslation, refreshAccount]);

  // While a translation runs, Android is told to keep the app going out of sight, with a notification that says
  // how far it is.
  const runningJobs = ownJobs.filter((j) => j.state === 'running');
  const keepTitle = runningJobs.length === 0 ? '' : runningJobs.length === 1 ? `Translating ${runningJobs[0].title}` : `Translating ${runningJobs.length} books`;
  const keepText =
    runningJobs.length === 1 && runningJobs[0].pages > 0 ? `Page ${runningJobs[0].page} of ${runningJobs[0].pages}` : runningJobs.length > 1 ? runningJobs.map((j) => j.title).join(', ') : '';
  useEffect(() => {
    if (keepTitle) keepGoing(keepTitle, keepText);
    else letGo();
  }, [keepTitle, keepText]);
  useEffect(() => () => letGo(), []);

  // Nothing is left running behind an app that is going away.
  useEffect(() => {
    const handles = running.current;
    return () => {
      for (const handle of handles.values()) handle.stop();
    };
  }, []);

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

  /** Put a PDF made on the phone (photographed pages) on the shelf. */
  const addMade = useCallback((uri: string, name: string) => {
    setProblem(null);
    try {
      const book = addBook(uri, name, loadBooks());
      setOwn(loadBooks());
      return book;
    } catch (error) {
      setProblem(`The pages could not be put on the shelf. ${explain(error)}`);
      return null;
    }
  }, []);

  const remove = useCallback(
    (book: Book) => {
      if (book.sample) return;
      // Its translations stop and go with it. The engine closes its files before they are deleted.
      for (const [id, handle] of running.current) {
        if (id.startsWith(`${book.id}.`)) {
          handle.stop();
          handle.uniffiDestroy();
          running.current.delete(id);
        }
      }
      changeJobs((now) => (now.some((j) => j.bookId === book.id) ? now.filter((j) => j.bookId !== book.id) : now));
      // Read afresh, so that translations noted since the screen last drew are removed with it.
      setOwn((now) => {
        const gone = now.find((b) => b.id === book.id) ?? book;
        forgetPictures(gone);
        for (const t of gone.translations) if (t.file) forgetPictures(gone, t.file);
        return removeBook(gone, now);
      });
    },
    [changeJobs],
  );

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
      jobs: settings.sample ? [...ownJobs, ...sampleJobs] : ownJobs,
      translate,
      pause,
      account,
      allowance: left,
      refreshAccount,
      signOut,
      deleteAccount,
      settings,
      set,
      addPdf,
      addMade,
      remove,
      update,
      problem,
      clearProblem,
    }),
    [own, ownJobs, translate, pause, account, left, refreshAccount, signOut, deleteAccount, settings, set, addPdf, addMade, remove, update, problem, clearProblem],
  );

  return <Context.Provider value={store}>{children}</Context.Provider>;
}

export function useStore(): Store {
  const store = useContext(Context);
  if (!store) throw new Error('useStore outside StoreProvider');
  return store;
}
