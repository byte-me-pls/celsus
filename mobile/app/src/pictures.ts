/**
 * Pages drawn as pictures by the engine: the page as it is laid out, with its figures, and the pages of a scan.
 * They are kept in the cache folder, one file per page and width, and drawn again only when the system has
 * cleared it.
 */
import { useEffect, useRef, useState } from 'react';
import { Directory, File, Paths } from 'expo-file-system';

import { PageDrawer } from './engine';
import { pathIn, pathOf } from './library';
import type { Book } from './library';

export type Picture = { uri: string; width: number; height: number };
type State = { key: string; picture?: Picture; failed?: boolean };

const plain = (uri: string) => decodeURIComponent(uri.replace(/^file:\/\//, ''));

/** The folder a book's (or one translation's) pictures are kept in. */
function folderOf(book: Book, translation?: string): Directory {
  const name = (translation ?? book.id).replace(/[^A-Za-z0-9.-]/g, '_');
  const dir = new Directory(Paths.cache, 'pages', name);
  if (!dir.exists) dir.create({ intermediates: true });
  return dir;
}

/** Forget the pictures of a book, after its file or a translation changed. */
export function forgetPictures(book: Book, translation?: string) {
  try {
    const dir = new Directory(Paths.cache, 'pages', (translation ?? book.id).replace(/[^A-Za-z0-9.-]/g, '_'));
    if (dir.exists) dir.delete();
  } catch {
    // A cache that cannot be cleared is cleared by the system in time.
  }
}

/**
 * Page `page` of `book` (or of its translation file) drawn `width` pixels wide. Undefined while it is being
 * drawn; `failed` when the engine could not draw it.
 */
export function usePagePicture(
  book: Book,
  translation: string | undefined,
  page: number,
  width: number,
  version: number,
): { picture?: Picture; failed: boolean } {
  const drawer = useRef<PageDrawer | null>(null);
  const [state, setState] = useState<State>({ key: '' });
  // Widths in steps, so that a slightly different window does not draw every page again.
  const wide = Math.min(2400, Math.max(320, Math.ceil(width / 160) * 160));
  const key = `${translation ?? ''}|${page}|${wide}|${version}`;

  useEffect(() => {
    if (book.sample) return;
    try {
      drawer.current = PageDrawer.open(translation ? pathIn(translation) : pathOf(book)) as PageDrawer;
    } catch {
      drawer.current = null;
    }
    return () => {
      drawer.current?.uniffiDestroy();
      drawer.current = null;
    };
    // A translation that grows is drawn from its new file.
  }, [book.id, book.file, translation, version]);

  useEffect(() => {
    if (book.sample) return;
    const d = drawer.current;
    if (!d) {
      setState({ key, failed: true });
      return;
    }
    const file = new File(folderOf(book, translation), `${page}-${wide}-${version}.png`);
    const sizes = new File(folderOf(book, translation), `${page}-${wide}-${version}.json`);
    if (file.exists && sizes.exists) {
      try {
        const { width: w, height: h } = JSON.parse(sizes.textSync()) as { width: number; height: number };
        setState({ key, picture: { uri: file.uri, width: w, height: h } });
        return;
      } catch {
        // Drawn again below.
      }
    }
    setState({ key });
    let stopped = false;
    try {
      d.draw(page, wide, plain(file.uri));
    } catch {
      setState({ key, failed: true });
      return;
    }
    const look = setInterval(() => {
      if (stopped) return;
      for (const done of d.drawn()) {
        if (done.number !== page) continue;
        stopped = true;
        clearInterval(look);
        if (!done.path) {
          setState({ key, failed: true });
          return;
        }
        sizes.writeSync(JSON.stringify({ width: done.width, height: done.height }));
        setState({ key, picture: { uri: file.uri, width: done.width, height: done.height } });
      }
    }, 120);
    return () => {
      stopped = true;
      clearInterval(look);
    };
  }, [key]);

  const current = state.key === key ? state : { key };
  return { picture: current.picture, failed: !!current.failed };
}
