import { type ComponentRef, useEffect, useMemo, useRef, useState } from 'react';
import { Image, PixelRatio, Pressable, ScrollView, StyleSheet, Text, type TextStyle, View, useWindowDimensions } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import Svg, { Path, Text as SvgText } from 'react-native-svg';

import { Icon } from '../components/Icon';
import type { PdfBook } from '../engine';
import { languageName } from '../languages';
import { usePagePicture } from '../pictures';
import { shareTranslation } from '../share';
import { type Book, explain, openPdf } from '../library';
import { useNav } from '../nav';
import { type ReaderPrefs, faceStyle, leading, papers } from '../readerPrefs';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Primary, Screen, Segmented, Sub, number, text, useNotBuilt } from '../ui';

type Page = ReturnType<PdfBook['pageText']>;
type Block = Page['blocks'][number];
type Paper = (typeof papers)[ReaderPrefs['paper']];
type Lang = 'translation' | 'original';

/** The printed page of the design: parchment and brown ink. */
const sheet = { ground: '#f5ecdb', ink: '#3b332a', soft: '#534a3f', line: '#ad9d83', accent: '#b5622e' };

/**
 * The design's own sample page, shown for a sample book, which has no file. `translation` is the English, and
 * `original` the German it was made from.
 */
const samplePage = {
  translation: {
    run: 'Thermodynamics',
    h: '3.2 The first law of thermodynamics',
    p1: 'The change in the internal energy of a closed system equals the heat supplied to the system minus the work done by the system on its surroundings. Energy cannot be created; it only changes form.',
    cap: 'Figure 3.4 · Pressure–volume curve for isothermal expansion',
    p2: 'The area under the curve gives the work done by the gas as it expands.',
    p3: 'At constant volume no work is done, so all the heat raises the internal energy. At constant pressure, part of the heat goes into the work of expansion.',
  },
  original: {
    run: 'Thermodynamik',
    h: '3.2 Der erste Hauptsatz der Thermodynamik',
    p1: 'Die Änderung der inneren Energie eines geschlossenen Systems ist gleich der zugeführten Wärme abzüglich der vom System an der Umgebung verrichteten Arbeit. Energie kann nicht erzeugt werden; sie wechselt nur ihre Form.',
    cap: 'Abbildung 3.4 · Druck-Volumen-Kurve bei isothermer Expansion',
    p2: 'Die Fläche unter der Kurve entspricht der Arbeit, die das Gas bei der Expansion verrichtet.',
    p3: 'Bei konstantem Volumen wird keine Arbeit verrichtet; die gesamte Wärme erhöht die innere Energie. Bei konstantem Druck fließt ein Teil der Wärme in die Expansionsarbeit.',
  },
} as const;

/** The size most of a page's text is set in: the size that covers the most characters. */
function commonSize(blocks: Block[]): number {
  const weight = new Map<number, number>();
  for (const block of blocks) {
    if (block.protected) continue;
    const size = Math.round(block.fontSize * 2) / 2;
    weight.set(size, (weight.get(size) ?? 0) + block.text.length);
  }
  let best = 0;
  let most = -1;
  for (const [size, characters] of weight) {
    if (characters > most) {
      best = size;
      most = characters;
    }
  }
  return best || 11;
}

/** A real page's blocks as running text, in reading order, at the reader's chosen size. */
function Reflowed({ page, prefs, paper }: { page: Page; prefs: ReaderPrefs; paper: Paper }) {
  const body = useMemo(() => commonSize(page.blocks), [page]);
  const lineHeight = Math.round(prefs.size * leading[prefs.spacing]);
  return (
    <>
      {page.blocks.map((block, i) => {
        const align: TextStyle = { textAlign: block.centered ? 'center' : 'left' };
        if (block.protected) {
          // Formulas and tables are not reflowed or translated; they stand apart, as the engine left them.
          const size = prefs.keep ? Math.max(9, block.fontSize) : prefs.size;
          return (
            <View key={i} style={[styles.box, { borderColor: paper.line, backgroundColor: paper.box }]}>
              <Text selectable style={[faceStyle(prefs.face, block.bold, block.italic), align, { fontSize: size, lineHeight: Math.round(size * 1.4), color: paper.ink }]}>
                {block.text}
              </Text>
            </View>
          );
        }
        const ratio = block.fontSize / body;
        if (ratio >= 1.15) {
          // Clearly larger than the body: a heading. It grows with the body, up to the design's 30 at 17.
          const size = Math.round(prefs.size * Math.min(ratio, 30 / 17));
          return (
            <Text key={i} selectable accessibilityRole="header" style={[styles.heading, align, { fontSize: size, lineHeight: Math.round(size * 1.15), color: paper.ink }]}>
              {block.text}
            </Text>
          );
        }
        // Smaller than the body (captions, footnotes) stays smaller, in the softer colour.
        const small = ratio <= 0.88;
        const size = small ? Math.max(12, Math.round(prefs.size * ratio)) : prefs.size;
        return (
          <Text
            key={i}
            selectable
            style={[
              faceStyle(prefs.face, block.bold, block.italic),
              align,
              { fontSize: size, lineHeight: small ? Math.round(size * 1.4) : lineHeight, color: small ? paper.soft : paper.ink },
            ]}
          >
            {block.text}
          </Text>
        );
      })}
    </>
  );
}

/** A real page as a sheet: each block's text where the PDF has it. Pictures are not drawn. */
function Sheet({ page, width }: { page: Page; width: number }) {
  const scale = width / page.width;
  return (
    <View style={[styles.sheet, { width, height: page.height * scale }]}>
      {page.blocks.map((block, i) => {
        const size = block.fontSize * scale;
        const height = (block.bottom - block.top) * scale;
        // The engine gives the block's box but not its lines; share the height among the lines it must hold.
        const lines = Math.max(1, Math.round(height / (size * 1.2)));
        return (
          <Text
            key={i}
            allowFontScaling={false}
            style={[
              styles.placed,
              {
                left: block.left * scale,
                top: block.top * scale,
                width: (block.right - block.left) * scale,
                fontSize: size,
                lineHeight: height / lines,
                textAlign: block.centered ? 'center' : 'left',
                fontFamily: block.italic ? fonts.serifItalic : block.bold ? fonts.semibold : fonts.sans,
              },
            ]}
          >
            {block.text}
          </Text>
        );
      })}
    </View>
  );
}

/** The pressure–volume curve of the sample page. */
function Curve({ tall, ink, stroke, accent }: { tall: boolean; ink: string; stroke: string; accent: string }) {
  return tall ? (
    <Svg viewBox="0 0 346 190" style={styles.curveTall} accessibilityRole="image" accessibilityLabel="Pressure–volume curve">
      <Path d="M70 28C92 90 150 132 300 142V160H70Z" fill={accent} fillOpacity={0.18} />
      <Path d="M44 14V160H322" fill="none" stroke={stroke} strokeWidth={2.4} />
      <Path d="M70 28C92 90 150 132 300 142" fill="none" stroke={accent} strokeWidth={4} strokeLinecap="round" />
      <SvgText x={16} y={34} fill={ink} fontSize={26} fontStyle="italic" fontFamily={fonts.serifItalic}>
        P
      </SvgText>
      <SvgText x={310} y={186} fill={ink} fontSize={26} fontStyle="italic" fontFamily={fonts.serifItalic}>
        V
      </SvgText>
    </Svg>
  ) : (
    <Svg viewBox="0 0 346 150" style={styles.curve} accessibilityRole="image" accessibilityLabel="Pressure–volume curve">
      <Path d="M70 22C92 70 150 104 300 112V126H70Z" fill={accent} fillOpacity={0.16} />
      <Path d="M44 14V126H322" fill="none" stroke={stroke} strokeWidth={1.4} />
      <Path d="M70 22C92 70 150 104 300 112" fill="none" stroke={accent} strokeWidth={2.2} strokeLinecap="round" />
      <SvgText x={28} y={24} fill={ink} fontSize={13} fontFamily={fonts.serifItalic}>
        P
      </SvgText>
      <SvgText x={318} y={143} fill={ink} fontSize={13} fontFamily={fonts.serifItalic}>
        V
      </SvgText>
    </Svg>
  );
}

/** The sample page reflowed, as the design draws it, following the reading settings. */
function SampleReflowed({ lang, prefs, paper }: { lang: Lang; prefs: ReaderPrefs; paper: Paper }) {
  const c = samplePage[lang];
  const para = [faceStyle(prefs.face), { fontSize: prefs.size, lineHeight: Math.round(prefs.size * leading[prefs.spacing]), color: paper.ink }];
  const heading = Math.round((prefs.size * 30) / 17);
  return (
    <>
      <Text accessibilityRole="header" style={[styles.heading, { fontSize: heading, lineHeight: Math.round(heading * 1.1), color: paper.ink }]}>
        {c.h}
      </Text>
      <Text style={para}>{c.p1}</Text>
      <View style={[styles.box, { borderColor: paper.line, backgroundColor: paper.box }]}>
        <Text style={[styles.formula, { color: paper.ink }]}>ΔU = Q − W</Text>
      </View>
      <View style={styles.figure}>
        <View style={[styles.figureGround, { backgroundColor: paper.box }]}>
          <Curve tall={false} ink={paper.ink} stroke={paper.soft} accent={colors.ember} />
        </View>
        <Text style={[styles.caption, { color: paper.soft }]}>{c.cap}</Text>
      </View>
      <Text style={para}>{c.p2}</Text>
    </>
  );
}

/** The sample page as it is printed: two columns on parchment. */
function SampleSheet({ lang, width }: { lang: Lang; width: number }) {
  const c = samplePage[lang];
  return (
    <View style={[styles.sheet, styles.sampleSheet, { width, minHeight: (width * 484) / 342 }]}>
      <View style={styles.running}>
        <Text allowFontScaling={false} style={styles.runningText}>
          TD 204 · {c.run}
        </Text>
        <Text allowFontScaling={false} style={styles.runningText}>
          3
        </Text>
      </View>
      <View style={styles.columns}>
        <View style={[styles.column, { gap: 8 }]}>
          <Text allowFontScaling={false} style={styles.sheetHeading}>
            {c.h}
          </Text>
          <Text allowFontScaling={false} style={styles.sheetBody}>
            {c.p1}
          </Text>
          <Text allowFontScaling={false} style={styles.sheetFormula}>
            ΔU = Q − W
          </Text>
          <Text allowFontScaling={false} style={styles.sheetBody}>
            {c.p3}
          </Text>
        </View>
        <View style={[styles.column, { gap: 6 }]}>
          <Curve tall ink={sheet.ink} stroke={sheet.ink} accent={sheet.accent} />
          <Text allowFontScaling={false} style={styles.sheetCaption}>
            {c.cap}
          </Text>
          <Text allowFontScaling={false} style={[styles.sheetBody, { marginTop: 4 }]}>
            {c.p2}
          </Text>
        </View>
      </View>
    </View>
  );
}

/** A book that is no longer on the shelf (removed, or the sample library switched off). */
function Gone() {
  const nav = useNav();
  return (
    <Screen title="Reader">
      <View style={styles.rule} />
      <Text style={text.lead}>This book is no longer on the shelf</Text>
      <Sub>It was removed, or the sample library was switched off.</Sub>
      <Primary label="Back to the library" onPress={() => nav.go('library')} style={styles.stateButton} />
    </Screen>
  );
}

export function Reader({ bookId }: { bookId: string }) {
  const store = useStore();
  const book = store.books.find((b) => b.id === bookId);
  return book ? <Open book={book} /> : <Gone />;
}

function Open({ book }: { book: Book }) {
  const store = useStore();
  const nav = useNav();
  const insets = useSafeAreaInsets();
  const window = useWindowDimensions();
  const { notice, tell } = useNotBuilt();
  const scroller = useRef<ComponentRef<typeof ScrollView>>(null);

  const prefs = store.settings.reader;
  const target = store.settings.target;
  const pages = Math.max(1, book.pages);
  const translation = book.translations.find((t) => t.language === target);
  // The sample page has a translation written out, in English alone. A real book has one once the engine has
  // written its file.
  const translatedFile = book.sample ? undefined : translation?.file;
  const translated = book.sample ? target === 'en' && !!translation && translation.progress > 0 : !!translatedFile;

  const [lang, setLang] = useState<Lang>(translated ? 'translation' : 'original');
  const [page, setPage] = useState(() => Math.min(pages, Math.max(1, book.page ?? 1)));
  const [pdf, setPdf] = useState<PdfBook | null>(null);
  const [openProblem, setOpenProblem] = useState<string | null>(null);
  // Which file is open: the translation, or the book as it was written.
  const showing = lang === 'translation' && translatedFile ? translatedFile : undefined;
  const [read, setRead] = useState<{ number: number; page?: Page; problem?: string } | null>(null);

  // Open the file once, and close it when the reader is left.
  useEffect(() => {
    if (book.sample) return;
    let opened: PdfBook | null = null;
    try {
      opened = openPdf(book, showing);
      setPdf(opened);
      setOpenProblem(null);
    } catch (error) {
      setOpenProblem(explain(error));
    }
    return () => {
      setPdf(null);
      opened?.uniffiDestroy();
    };
    // The book object changes whenever its page is saved; the file does not. A translation that is still
    // growing is opened again as more of it is written.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [book.id, book.file, showing, showing ? translation?.progress : 0]);

  // One page at a time: the engine answers on this thread.
  useEffect(() => {
    if (!pdf) return;
    try {
      setRead({ number: page, page: pdf.pageText(page) });
    } catch (error) {
      setRead({ number: page, problem: explain(error) });
    }
  }, [pdf, page]);

  const turn = (to: number) => {
    if (book.sample) {
      tell('A sample book has no file behind it, only this one page.');
      return;
    }
    const next = Math.min(pages, Math.max(1, to));
    if (next === page) return;
    setPage(next);
    store.update(book.id, { page: next });
    scroller.current?.scrollTo({ y: 0, animated: false });
  };

  const phone = prefs.view === 'phone';
  const showingText = lang === 'original' || translated;
  // The chosen paper is for reflowed text; the page view and the states stay on black.
  const paper = papers[phone && showingText ? prefs.paper : 'black'];
  const sheetWidth = window.width - 48;
  const current = read && read.number === page ? read : null;
  // The page drawn as it is laid out, for the page view and for pages with no text to read.
  const wantPicture = !book.sample && !openProblem && (!phone || (current?.page?.blocks.length ?? 1) === 0);
  const drawing = usePagePicture(
    book,
    wantPicture ? showing : undefined,
    page,
    wantPicture ? sheetWidth * PixelRatio.get() : 0,
    showing ? (translation?.progress ?? 0) : 0,
  );
  const drawnPage = wantPicture && drawing.picture ? (
    <Image
      source={{ uri: drawing.picture.uri }}
      style={[styles.drawn, { width: sheetWidth, height: (sheetWidth * drawing.picture.height) / drawing.picture.width }]}
      resizeMode="contain"
      accessibilityLabel={`Page ${page}`}
    />
  ) : null;

  const translatedPages = translation ? Math.round((translation.progress / 100) * pages) : 0;
  const status =
    translation && (book.sample || translatedFile)
      ? `${number(translatedPages)} ${translatedPages === 1 ? 'page' : 'pages'} translated${translation.progress < 100 ? ', more coming' : ''}`
      : 'Not translated yet';

  let content;
  if (!showingText) {
    content = (
      <View style={styles.state}>
        <View style={styles.rule} />
        <Text style={text.lead}>Not translated yet</Text>
        <Sub>
          This {book.kind === 'note' ? 'note' : 'book'} has no {languageName(target)} translation. “Original” shows it as it was written.
        </Sub>
        <Primary label={`Translate into ${languageName(target)}`} onPress={() => nav.push({ name: 'translate', bookId: book.id })} style={styles.stateButton} />
      </View>
    );
  } else if (book.sample) {
    content = phone ? (
      <View style={styles.article}>
        <SampleReflowed lang={lang} prefs={prefs} paper={paper} />
        <Text style={[styles.note, { color: paper.soft }]}>A sample page. Sample books have no file behind them.</Text>
      </View>
    ) : (
      <View style={styles.pageView}>
        <SampleSheet lang={lang} width={sheetWidth} />
        <Sub style={styles.note}>The page as it is laid out in the PDF. “Fit to phone” is easier to read.</Sub>
        <Sub style={styles.note}>A sample page. Sample books have no file behind them.</Sub>
      </View>
    );
  } else if (openProblem || current?.problem) {
    content = (
      <View style={styles.state}>
        <View style={styles.rule} />
        <Text style={text.lead}>{openProblem ? 'This file could not be opened' : `Page ${number(page)} could not be read`}</Text>
        <Sub>{openProblem ?? current?.problem}</Sub>
      </View>
    );
  } else if (!current?.page) {
    content = (
      <View style={styles.state}>
        <Sub>Opening…</Sub>
      </View>
    );
  } else if (current.page.blocks.length === 0) {
    content = drawnPage ? (
      <View style={styles.pageView}>
        {drawnPage}
        <Sub style={styles.note}>This page has no text to translate: it is a picture or a scan. Reading scans is not built yet.</Sub>
      </View>
    ) : (
      <View style={styles.state}>
        <View style={styles.rule} />
        <Text style={text.lead}>No text on this page</Text>
        <Sub>{drawing.failed ? 'It may be a picture or a scan, and it could not be drawn.' : 'Drawing the page…'}</Sub>
      </View>
    );
  } else if (phone) {
    content = (
      <View style={styles.article}>
        <Reflowed page={current.page} prefs={prefs} paper={paper} />
      </View>
    );
  } else {
    content = (
      <View style={styles.pageView}>
        {drawnPage ?? <Sheet page={current.page} width={sheetWidth} />}
        <Sub style={styles.note}>The page as it is laid out in the PDF. “Fit to phone” is easier to read.</Sub>
        {!drawnPage && (
          <Sub style={styles.note}>{drawing.failed ? 'The page could not be drawn: only its text is placed.' : 'Drawing the page… Its text is placed meanwhile.'}</Sub>
        )}
      </View>
    );
  }

  return (
    <View style={styles.whole}>
      <Screen
        title={book.title}
        subtitle={`${book.kind === 'note' ? 'Lecture note' : 'Book'} · ${number(book.pages)} ${book.pages === 1 ? 'page' : 'pages'}`}
        scroll={false}
        right={
          <View style={styles.tools}>
          {translatedFile && (
            <Pressable
              onPress={() => void shareTranslation(book, target).then((problem) => problem && tell(problem))}
              accessibilityRole="button"
              accessibilityLabel="Share the translated PDF"
              style={styles.aa}
            >
              <Icon name="share" color={colors.ink} size={20} />
            </Pressable>
          )}
          <Pressable
            onPress={() => nav.push({ name: 'readerSettings' })}
            accessibilityRole="button"
            accessibilityLabel="Reading settings"
            style={styles.aa}
          >
            <Text style={styles.aaText}>Aa</Text>
          </Pressable>
          </View>
        }
      >
        <View style={styles.switches}>
          <Segmented
            label="View"
            style={styles.viewSwitch}
            value={prefs.view}
            onChange={(view) => store.set({ reader: { ...store.settings.reader, view } })}
            options={[
              { value: 'phone', label: 'Fit to phone' },
              { value: 'page', label: 'Original page' },
            ]}
          />
          <Segmented<Lang>
            label="Language"
            style={styles.langSwitch}
            value={lang}
            onChange={setLang}
            options={[
              { value: 'translation', label: languageName(target) },
              { value: 'original', label: 'Original' },
            ]}
          />
        </View>

        <ScrollView ref={scroller} style={{ flex: 1, backgroundColor: paper.ground }} contentContainerStyle={styles.scrolled}>
          {content}
        </ScrollView>

        <View style={[styles.footer, { paddingBottom: 8 + insets.bottom }]}>
          <Pressable
            onPress={() => turn(page - 1)}
            disabled={!book.sample && page <= 1}
            accessibilityRole="button"
            accessibilityLabel="Previous page"
            accessibilityState={{ disabled: !book.sample && page <= 1 }}
            style={[styles.turn, !book.sample && page <= 1 && styles.dim]}
          >
            <Icon name="back" color={colors.ink} size={20} />
          </Pressable>
          <View style={styles.progress}>
            <View style={styles.progressText}>
              <Text style={styles.pageOf}>
                Page {number(page)} / {number(pages)}
              </Text>
              <Text style={styles.status} numberOfLines={1}>
                {status}
              </Text>
            </View>
            <View
              style={styles.track}
              accessibilityRole="progressbar"
              accessibilityValue={{ min: 1, max: pages, now: page }}
            >
              {/* Grey: how far the translation has got. Ember: how far the reader has. */}
              {translation && (book.sample || translatedFile) && <View style={[styles.trackPart, { width: `${translation.progress}%`, backgroundColor: colors.line2 }]} />}
              <View style={[styles.trackPart, { width: `${(page / pages) * 100}%`, backgroundColor: colors.ember }]} />
            </View>
          </View>
          <Pressable
            onPress={() => turn(page + 1)}
            disabled={!book.sample && page >= pages}
            accessibilityRole="button"
            accessibilityLabel="Next page"
            accessibilityState={{ disabled: !book.sample && page >= pages }}
            style={[styles.turn, !book.sample && page >= pages && styles.dim]}
          >
            <View style={styles.flipped}>
              <Icon name="back" color={colors.ink} size={20} />
            </View>
          </Pressable>
        </View>
      </Screen>
      {notice}
    </View>
  );
}

const styles = StyleSheet.create({
  whole: { flex: 1 },
  aa: { width: 44, height: 44, borderRadius: 22, backgroundColor: colors.raised, alignItems: 'center', justifyContent: 'center' },
  tools: { flexDirection: 'row', gap: 8 },
  aaText: { fontFamily: fonts.serif, fontSize: 19, color: colors.ink },
  switches: { flexDirection: 'row', gap: 10, paddingHorizontal: 16, paddingTop: 6, paddingBottom: 12 },
  viewSwitch: { flex: 3 },
  langSwitch: { flex: 2 },
  scrolled: { flexGrow: 1 },

  article: { paddingTop: 10, paddingHorizontal: 22, paddingBottom: 28, gap: 16 },
  heading: { fontFamily: fonts.serif },
  box: { padding: 16, borderWidth: 1, borderRadius: 12 },
  formula: { fontFamily: fonts.serifItalic, fontSize: 26, lineHeight: 31, textAlign: 'center' },
  figure: { gap: 8 },
  figureGround: { borderRadius: 12, overflow: 'hidden' },
  curve: { width: '100%', aspectRatio: 346 / 150 },
  curveTall: { width: '100%', aspectRatio: 346 / 190 },
  caption: { fontFamily: fonts.sans, fontSize: 13, lineHeight: 18 },
  note: { fontFamily: fonts.sans, fontSize: 13, lineHeight: 19 },

  pageView: { paddingTop: 6, paddingHorizontal: 24, paddingBottom: 24, gap: 14 },
  drawn: { backgroundColor: '#ffffff', borderRadius: 3 },
  sheet: {
    backgroundColor: sheet.ground,
    borderRadius: 3,
    overflow: 'hidden',
    shadowColor: '#000',
    shadowOffset: { width: 0, height: 14 },
    shadowOpacity: 0.6,
    shadowRadius: 30,
    elevation: 8,
  },
  placed: { position: 'absolute', color: sheet.ink },
  sampleSheet: { paddingTop: 24, paddingHorizontal: 22, paddingBottom: 18, gap: 14 },
  running: { flexDirection: 'row', justifyContent: 'space-between', paddingBottom: 6, borderBottomWidth: StyleSheet.hairlineWidth, borderBottomColor: sheet.line },
  runningText: { fontFamily: fonts.sans, fontSize: 6.5, letterSpacing: 0.4, textTransform: 'uppercase', color: sheet.soft },
  columns: { flex: 1, flexDirection: 'row', gap: 16 },
  column: { flex: 1, minWidth: 0 },
  sheetHeading: { fontFamily: fonts.serif, fontSize: 15, lineHeight: 16.5, color: sheet.ink },
  sheetBody: { fontFamily: fonts.sans, fontSize: 8, lineHeight: 12, color: sheet.ink },
  sheetFormula: { paddingVertical: 8, textAlign: 'center', fontFamily: fonts.serifItalic, fontSize: 13, lineHeight: 15.5, color: sheet.ink },
  sheetCaption: { fontFamily: fonts.sans, fontSize: 7, lineHeight: 10, color: sheet.soft },

  state: { paddingTop: 16, paddingHorizontal: 22, paddingBottom: 28, gap: 8 },
  rule: { height: 1, backgroundColor: colors.line, marginBottom: 8 },
  stateButton: { marginTop: 12 },

  footer: {
    flexDirection: 'row',
    alignItems: 'center',
    gap: 8,
    paddingTop: 8,
    paddingHorizontal: 12,
    backgroundColor: colors.ground,
    borderTopWidth: 1,
    borderTopColor: colors.raised2,
  },
  turn: { width: 44, height: 44, borderRadius: 22, backgroundColor: colors.raised, alignItems: 'center', justifyContent: 'center' },
  dim: { opacity: 0.4 },
  flipped: { transform: [{ scaleX: -1 }] },
  progress: { flex: 1, gap: 8 },
  progressText: { flexDirection: 'row', justifyContent: 'space-between', gap: 8 },
  pageOf: { flexShrink: 0, fontFamily: fonts.medium, fontSize: 12, lineHeight: 16, color: colors.ink },
  status: { flex: 1, textAlign: 'right', fontFamily: fonts.sans, fontSize: 12, lineHeight: 16, color: colors.soft },
  track: { height: 4, borderRadius: 2, backgroundColor: colors.raised2, overflow: 'hidden' },
  trackPart: { position: 'absolute', left: 0, top: 0, height: 4, borderRadius: 2 },
});
