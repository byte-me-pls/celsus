import { Directory, Paths } from 'expo-file-system';
import { useEffect, useState } from 'react';

import { ModelDownload, readingModelsReady, readingModelsSize } from './engine';

/**
 * The models that read the words off scanned pages. They are not part of the app: they are fetched once, when
 * the reader asks, and kept with the app's documents. Without them a page that is only a picture is left as it is.
 */
export const readingModels = (): string => {
  const dir = new Directory(Paths.document, 'models', 'ppocrv6-small');
  return decodeURIComponent(dir.uri.replace(/^file:\/\//, '')).replace(/\/$/, '');
};

export const readingModelsBytes = (): number => Number(readingModelsSize());

/** Whether the models are on the phone, whole. */
export const haveReadingModels = (): boolean => {
  try {
    return readingModelsReady(readingModels());
  } catch {
    return false;
  }
};

export type Fetching = { done: number; total: number; problem?: string; finished: boolean };

// One fetch at a time, outliving the screen it was started from.
let download: ModelDownload | null = null;
const listeners = new Set<(now: Fetching | null) => void>();
let last: Fetching | null = null;
let timer: ReturnType<typeof setInterval> | null = null;

function tell(now: Fetching | null) {
  last = now;
  for (const listen of listeners) listen(now);
}

function poll() {
  if (!download) return;
  const p = download.progress();
  const now: Fetching = { done: Number(p.done), total: Number(p.total), finished: p.finished, problem: p.problem ?? undefined };
  tell(now);
  if (now.finished) {
    download.uniffiDestroy();
    download = null;
    if (timer) clearInterval(timer);
    timer = null;
  }
}

/** Start fetching the models, unless a fetch is going on. */
export function fetchReadingModels() {
  if (download) return;
  new Directory(Paths.document, 'models').create({ intermediates: true, idempotent: true });
  download = ModelDownload.start(readingModels()) as ModelDownload;
  tell({ done: 0, total: readingModelsBytes(), finished: false });
  timer = setInterval(poll, 300);
}

export function cancelReadingModels() {
  download?.cancel();
}

/** The models as they stand now: on the phone, being fetched, or neither. */
export function useReadingModels() {
  const [ready, setReady] = useState(haveReadingModels);
  const [fetching, setFetching] = useState<Fetching | null>(last);
  useEffect(() => {
    const listen = (now: Fetching | null) => {
      setFetching(now);
      if (now?.finished) setReady(haveReadingModels());
    };
    listeners.add(listen);
    return () => {
      listeners.delete(listen);
    };
  }, []);
  return { ready, fetching: fetching && !fetching.finished ? fetching : null, problem: fetching?.finished ? fetching.problem : undefined };
}
