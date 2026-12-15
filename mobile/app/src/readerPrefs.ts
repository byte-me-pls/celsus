import { Platform, type TextStyle } from 'react-native';

import { fonts } from './theme';

/** How the reader shows a book. Kept with the other settings. */
export type ReaderPrefs = {
  /** `phone`: the text reflowed to the screen. `page`: the page as it was laid out. */
  view: 'phone' | 'page';
  /** Body size of the reflowed text, in points. */
  size: number;
  /** Room between the lines of the reflowed text. */
  spacing: 'tight' | 'medium' | 'loose';
  /** `original` is a book serif that keeps the page's own bold and italic. */
  face: 'serif' | 'sans' | 'original';
  /** What the reflowed text is set on. */
  paper: 'black' | 'parchment' | 'white';
  /** Tap a sentence of a translation to see the original. Asked for; needs translating, which is not built. */
  peek: boolean;
  /** Tables and formulas keep the size they have in the PDF instead of following the text size. */
  keep: boolean;
};

export const defaultReaderPrefs: ReaderPrefs = {
  view: 'phone',
  size: 17,
  spacing: 'medium',
  face: 'serif',
  paper: 'black',
  peek: true,
  keep: true,
};

/** The smallest and largest text size the slider offers. */
export const SIZE_MIN = 14;
export const SIZE_MAX = 24;

/** Line height as a multiple of the text size. */
export const leading: Record<ReaderPrefs['spacing'], number> = { tight: 1.35, medium: 1.55, loose: 1.8 };

/** The colours of each paper: the ground, the text, softer text, hairlines and the ground of a set-apart box. */
export const papers: Record<ReaderPrefs['paper'], { ground: string; ink: string; soft: string; line: string; box: string }> = {
  black: { ground: '#000000', ink: '#f4efe8', soft: '#a39d94', line: '#33302c', box: '#0f0e0d' },
  parchment: { ground: '#f5ecdb', ink: '#3b332a', soft: '#534a3f', line: '#ad9d83', box: '#efe4cf' },
  white: { ground: '#ffffff', ink: '#1c1b19', soft: '#5a544c', line: '#d9d3c9', box: '#f7f5f1' },
};

/**
 * The font for a piece of reflowed text. The app's two families have few cuts (no bold serif, no italic sans),
 * so only "like the original", which uses the phone's own book serif, can show both bold and italic.
 */
export function faceStyle(face: ReaderPrefs['face'], bold = false, italic = false): TextStyle {
  if (face === 'sans') return { fontFamily: bold ? fonts.semibold : fonts.sans };
  if (face === 'original') {
    return {
      fontFamily: Platform.select({ ios: 'Georgia', default: 'serif' }),
      fontWeight: bold ? '700' : '400',
      fontStyle: italic ? 'italic' : 'normal',
    };
  }
  return { fontFamily: italic ? fonts.serifItalic : fonts.serif };
}
