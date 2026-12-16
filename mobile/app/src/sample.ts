import type { Book } from './library';

/**
 * Made-up books and translations, to look around the app before any of your own are there. They are shown only
 * while "Sample library" is on, and each is marked `sample`: no file stands behind them.
 */
const book = (
  id: string,
  title: string,
  author: string,
  language: string,
  pages: number,
  cloth: number,
  english: number | null,
  page?: number,
  more: { language: string; progress: number }[] = [],
): Book => ({
  id: `sample-${id}`,
  title,
  author,
  kind: 'book',
  language,
  file: '',
  pages,
  characters: pages * 1900,
  translations: [...(english === null ? [] : [{ language: 'en', progress: english }]), ...more],
  page,
  cloth,
  addedAt: 1_760_000_000_000 + cloth * 3,
  sample: true,
});

const note = (id: string, folder: string, week: number, pages: number, cloth: number, english: number | null): Book => ({
  id: `sample-${id}-${week}`,
  title: `${folder} · Woche ${week}`,
  kind: 'note',
  folder,
  language: 'German',
  file: '',
  pages,
  characters: pages * 1400,
  translations: english === null ? [] : [{ language: 'en', progress: english }],
  cloth,
  addedAt: 1_760_000_000_000 + week,
  sample: true,
});

export const sampleBooks: Book[] = [
  book('faust', 'Faust', 'J. W. von Goethe', 'German', 464, 9, 100, 153),
  book('verwandlung', 'Die Verwandlung', 'Franz Kafka', 'German', 96, 0, 100, 12),
  book('candide', 'Candide', 'Voltaire', 'French', 176, 1, 62, 40),
  book('siddhartha', 'Siddhartha', 'Hermann Hesse', 'German', 152, 2, 100, 88),
  book('miserables', 'Les Misérables', 'Victor Hugo', 'French', 1462, 3, 100, 301, [{ language: 'es', progress: 100 }]),
  book('principe', 'Il Principe', 'Niccolò Machiavelli', 'Italian', 140, 4, 100),
  book('bovary', 'Madame Bovary', 'Gustave Flaubert', 'French', 464, 5, null),
  book('kritik', 'Kritik der reinen Vernunft', 'Immanuel Kant', 'German', 856, 6, 18),
  book('quijote', 'Don Quijote', 'Miguel de Cervantes', 'Spanish', 1056, 7, 100),
  book('methode', 'Discours de la méthode', 'René Descartes', 'French', 96, 8, null),
  book('briest', 'Effi Briest', 'Theodor Fontane', 'German', 320, 3, 100),
  book('karenina', 'Anna Karenina', 'Lev Tolstoy', 'Russian', 864, 10, 40),
  ...[1, 2, 3, 4, 5, 6].map((w) => note('la', 'Lineare Algebra', w, 14, 2, w <= 5 ? 100 : null)),
  ...[1, 2, 3, 4, 5, 6, 7, 8, 9].map((w) => note('td', 'Thermodynamik', w, w === 5 ? 14 : 15, 9, w <= 5 ? 100 : null)),
  ...[1, 2, 3, 4].map((w) => note('oc', 'Organische Chemie', w, 12, 0, w <= 2 ? 100 : null)),
  ...[1, 2, 3, 4, 5, 6, 7].map((w) => note('sg', 'Signale', w, 14, 1, 100)),
  ...[1, 2, 3, 4, 5].map((w) => note('mo', 'Makroökonomik', w, 12, 7, w <= 3 ? 100 : null)),
];

/** A translation that is running, waiting or done. */
/** A block that was left in the original, and why. */
export type Left = { page: number; why: string };

/** What a finished or stopped translation did. */
export type JobReport = {
  translated: number;
  left: number;
  /** The first of the blocks left, with the reason for each. */
  blocks: Left[];
  requests: number;
  promptTokens: number;
  completionTokens: number;
};

/** A translation of one book into one language: running, stopped or done. */
export type Job = {
  id: string;
  bookId: string;
  title: string;
  language: string;
  /** Pages gone through so far. */
  page: number;
  pages: number;
  /** `paused`: stopped by the reader or by the app being closed. `failed`: it could not go on. */
  state: 'running' | 'paused' | 'done' | 'failed';
  /** While running: seconds until the provider is asked again. */
  waiting?: number;
  /** While running: scanned pages being read before they are translated. */
  reading?: { done: number; of: number };
  /** Scanned pages left as they are, for the models that read them are not on the phone. */
  scansUnread?: number;
  /** For a failed one: why. */
  problem?: string;
  when?: string;
  finishedAt?: number;
  /** Blocks the model did not answer properly, left in the original. */
  leftOriginal?: number;
  report?: JobReport;
  /** Who translates it: the reader's own provider, Celsus's service, or the test provider. */
  via?: 'own' | 'service' | 'test';
  /** Made with the test provider inside the app, which translates nothing. Kept by earlier versions. */
  test?: boolean;
  sample?: true;
};

export const sampleJobs: Job[] = [
  { id: 'j1', bookId: 'sample-candide', title: 'Candide', language: 'en', page: 109, pages: 176, state: 'running', sample: true },
  { id: 'j2', bookId: 'sample-kritik', title: 'Kritik der reinen Vernunft', language: 'en', page: 154, pages: 856, state: 'running', sample: true },
  { id: 'j3', bookId: 'sample-td-5', title: 'Thermodynamik · Woche 5', language: 'en', page: 14, pages: 14, state: 'done', when: 'just now', leftOriginal: 3, sample: true },
  { id: 'j4', bookId: 'sample-siddhartha', title: 'Siddhartha', language: 'en', page: 152, pages: 152, state: 'done', when: 'yesterday', sample: true },
  { id: 'j5', bookId: 'sample-la-3', title: 'Lineare Algebra · Woche 3', language: 'en', page: 14, pages: 14, state: 'done', when: 'Monday', sample: true },
];
