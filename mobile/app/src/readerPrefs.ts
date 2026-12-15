/** How the reader shows a book. Kept with the other settings. */
export type ReaderPrefs = {
  /** `phone`: the text reflowed to the screen. `page`: the page as it was laid out. */
  view: 'phone' | 'page';
  /** Body size of the reflowed text, in points. */
  size: number;
};

export const defaultReaderPrefs: ReaderPrefs = { view: 'phone', size: 17 };
