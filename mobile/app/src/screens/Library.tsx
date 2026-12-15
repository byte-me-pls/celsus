import { type ComponentRef, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  Alert,
  Animated,
  BackHandler,
  Easing,
  Pressable,
  ScrollView,
  StyleSheet,
  Text,
  View,
  useWindowDimensions,
} from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import Svg, { Path } from 'react-native-svg';

import { foldersOf, languageChips, plural } from '../components/BookInfo';
import { Icon } from '../components/Icon';
import { Binder, FACE, FaceBook, GHOST, GhostSlot, binderWidth } from '../components/ShelfPieces';
import { Spine, clothOf, sizeOf } from '../components/Spine';
import { type Book, countCharacters, explain } from '../library';
import { useNav } from '../nav';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Card, Chip, RoundButton, Row, Screen, TAB_BAR_ROOM, number, text } from '../ui';

const EDGE = 20;
const GAP = 3;
const SHELF = 186; // the books' 156 and the board's 30
const SHELF_GAP = 10;

type Item =
  | { kind: 'spine'; key: string; book: Book }
  | { kind: 'face'; key: string; book: Book }
  | { kind: 'binder'; key: string; folder: string; notes: number }
  | { kind: 'ghost'; key: string };

type Shelf = { key: string; name: string; count: number; items: Item[] };

function widthOf(item: Item): number {
  switch (item.kind) {
    case 'spine':
      return sizeOf(item.book).width;
    case 'face':
      return FACE.width + FACE.after;
    case 'binder':
      return binderWidth(item.notes);
    case 'ghost':
      return GHOST.width + GHOST.before;
  }
}

/** Stand the items on as many shelves as it takes: each holds what fits across the screen. */
function shelve(name: string, count: number, items: Item[], width: number): Shelf[] {
  const rows: Item[][] = [];
  let used = 0;
  for (const item of items) {
    const need = widthOf(item);
    if (rows.length === 0 || used + need > width) {
      rows.push([]);
      used = 0;
    }
    rows[rows.length - 1].push(item);
    used += need + GAP;
  }
  // Only the first shelf of a kind carries its name.
  return rows.map((row, i) => ({ key: `${name}-${i}`, name: i === 0 ? name : '', count, items: row }));
}

function summaryOf(books: Book[]): string {
  const notes = books.filter((b) => b.kind === 'note').length;
  const known = new Set(books.map((b) => b.language).filter(Boolean)).size;
  const counts = [plural(books.length - notes, 'book', 'books')];
  if (notes > 0) counts.push(plural(notes, 'lecture note', 'lecture notes'));
  return counts.join(', ') + (known > 0 ? ` · from ${plural(known, 'language', 'languages')}` : '');
}

export function Library() {
  const insets = useSafeAreaInsets();
  const { width, height: windowHeight } = useWindowDimensions();
  const nav = useNav();
  const store = useStore();
  const { books } = store;
  const { hideBar } = nav;

  const [picked, setPicked] = useState<string | null>(null);
  const [shown, setShown] = useState<Book | null>(null); // stays while the sheet slides away
  const [sheetHeight, setSheetHeight] = useState(0);
  const [countProblem, setCountProblem] = useState<string | null>(null);
  const slide = useRef(new Animated.Value(0)).current;
  const scroll = useRef<ComponentRef<typeof ScrollView>>(null);
  const scrolled = useRef(0);
  const viewport = useRef(0);
  const rows = useRef(new Map<string, number>());

  const selected = books.find((b) => b.id === picked) ?? null;
  const open = selected !== null;

  const shelves = useMemo(() => {
    const room = width - EDGE * 2;
    const standing = books.filter((b) => b.kind !== 'note');
    const reading = standing.filter((b) => b.page !== undefined);
    const rest = standing.filter((b) => b.page === undefined);
    const folders = foldersOf(books);
    const noteCount = folders.reduce((sum, f) => sum + f.notes.length, 0);
    const out: Shelf[] = [];
    if (reading.length > 0) {
      const items = reading.map<Item>((book, i) => ({ kind: i === 0 ? 'face' : 'spine', key: book.id, book }));
      out.push(...shelve('Reading', reading.length, items, room));
    }
    if (rest.length > 0) {
      out.push(...shelve('Books', rest.length, rest.map<Item>((book) => ({ kind: 'spine', key: book.id, book })), room));
    }
    if (books.length > 0) {
      const items = folders.map<Item>((f) => ({ kind: 'binder', key: `folder ${f.folder}`, folder: f.folder, notes: f.notes.length }));
      out.push(...shelve('Lecture notes', noteCount, [...items, { kind: 'ghost', key: 'ghost' }], room));
    }
    return out;
  }, [books, width]);

  useEffect(() => {
    if (selected) setShown(selected);
    hideBar(open);
    Animated.timing(slide, { toValue: open ? 1 : 0, duration: 400, easing: Easing.bezier(0.2, 0.8, 0.2, 1), useNativeDriver: true }).start();
    // `selected` changes identity whenever the store does; only the book it is matters here.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selected?.id, open, slide, hideBar]);

  // Keep what the sheet shows in step with the store (a count arriving, a page read).
  useEffect(() => {
    if (selected) setShown(selected);
  }, [selected]);

  useEffect(() => () => hideBar(false), [hideBar]);

  // On Android, Back puts the book down before it leaves the screen.
  useEffect(() => {
    if (!open) return;
    const sub = BackHandler.addEventListener('hardwareBackPress', () => {
      setPicked(null);
      return true;
    });
    return () => sub.remove();
  }, [open]);

  // Count what there is to translate the first time one of the reader's own books is looked at, and remember it.
  useEffect(() => {
    if (!selected || selected.sample || selected.characters !== undefined) return;
    let stopped = false;
    setCountProblem(null);
    countCharacters(selected, () => stopped)
      .then((characters) => {
        if (characters !== null) store.update(selected.id, { characters });
      })
      .catch((error) => {
        if (!stopped) setCountProblem(`This book's text could not be counted. ${explain(error)}`);
      });
    return () => {
      stopped = true;
    };
    // Only a different book, or this one's count arriving, should start or stop a count.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selected?.id, selected?.characters]);

  const pick = useCallback(
    (id: string, shelfKey: string) => {
      const next = id === picked ? null : id;
      setPicked(next);
      if (next === null) return;
      // Bring the book's shelf above where the sheet will stand, as the design shifts the shelves up.
      const top = rows.current.get(shelfKey);
      if (top === undefined || viewport.current === 0) return;
      const sheet = sheetHeight || 300;
      const lowest = top + SHELF + 8 - (viewport.current - sheet);
      const highest = Math.max(0, top - 24); // room for the lift
      if (scrolled.current < lowest) scroll.current?.scrollTo({ y: Math.min(lowest, highest), animated: true });
      else if (scrolled.current > highest) scroll.current?.scrollTo({ y: highest, animated: true });
    },
    [picked, sheetHeight],
  );

  const remove = useCallback(() => {
    if (!selected || selected.sample) return;
    const book = selected;
    Alert.alert('Remove from library?', `"${book.title}" and its file in Celsus will be deleted from this phone.`, [
      { text: 'Cancel', style: 'cancel' },
      {
        text: 'Remove',
        style: 'destructive',
        onPress: () => {
          setPicked(null);
          store.remove(book);
        },
      },
    ]);
  }, [selected, store]);

  const leave = (route: Parameters<typeof nav.push>[0]) => {
    setPicked(null);
    nav.push(route);
  };

  const problem = store.problem ?? countProblem;
  const empty = books.length === 0;
  const away = (sheetHeight || windowHeight) + 8;

  return (
    <Screen
      heading="Library"
      scroll={false}
      right={
        <>
          {/* How many pages are left is not known until there are accounts, so the pill only leads to the plans. */}
          <Pressable onPress={() => nav.push({ name: 'plans' })} accessibilityRole="button" style={styles.pill}>
            <Text style={styles.pillText}>Plans</Text>
          </Pressable>
          {!empty && (
            <RoundButton label="Search library" onPress={() => nav.push({ name: 'search' })}>
              <Icon name="search" color={colors.ink} size={20} weight={1.7} />
            </RoundButton>
          )}
          <RoundButton label="Add PDF" accent onPress={() => void store.addPdf()}>
            <Icon name="plus" color={colors.onEmber} size={20} weight={2} />
          </RoundButton>
        </>
      }
    >
      {!empty && <Text style={styles.summary}>{summaryOf(books)}</Text>}
      {problem !== null && (
        <Pressable
          onPress={() => {
            store.clearProblem();
            setCountProblem(null);
          }}
          accessibilityRole="button"
          accessibilityHint="Dismisses this message"
          style={styles.problem}
        >
          <Text style={styles.problemText}>{problem}</Text>
        </Pressable>
      )}

      {empty ? (
        <ScrollView contentContainerStyle={[styles.empty, { paddingBottom: TAB_BAR_ROOM + insets.bottom }]}>
          <View style={styles.emptyInner}>
            <View style={styles.emptyShelf}>
              <GhostSlot label="Add your first document" width={52} height={112} onPress={() => void store.addPdf()} />
            </View>
            <Text style={styles.emptyCap}>Books</Text>
          </View>
          <View style={styles.emptyWords}>
            <Text style={styles.emptyTitle} accessibilityRole="header">
              Your shelves are empty
            </Text>
            <Text style={styles.emptyText}>Add your first document. Everything you translate stands here by its spine.</Text>
          </View>
          <Card>
            <Row
              first
              minHeight={64}
              label="Add a PDF"
              sub="From the files on this phone"
              chevron
              left={
                <View style={styles.disc}>
                  <Svg width={20} height={20} viewBox="0 0 24 24" fill="none" stroke={colors.ember} strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round">
                    <Path d="M7 3h7l4 4v14H7zM14 3v4h4" />
                  </Svg>
                </View>
              }
              onPress={() => void store.addPdf()}
            />
            <Row
              minHeight={64}
              label="Capture a page"
              sub="Photograph a page on paper"
              chevron
              left={
                <View style={styles.disc}>
                  <Icon name="camera" color={colors.ember} size={20} />
                </View>
              }
              onPress={() => nav.push({ name: 'camera' })}
            />
            <Row
              minHeight={64}
              label="Look around with sample books"
              sub="A made-up library, to see how the app works"
              chevron
              left={
                <View style={styles.disc}>
                  <Icon name="library" color={colors.ember} size={20} />
                </View>
              }
              onPress={() => store.set({ sample: true })}
            />
          </Card>
        </ScrollView>
      ) : (
        <ScrollView
          ref={scroll}
          onLayout={(e) => (viewport.current = e.nativeEvent.layout.height)}
          onScroll={(e) => (scrolled.current = e.nativeEvent.contentOffset.y)}
          scrollEventThrottle={32}
          // Room under the last shelf for the tab bar, and for the sheet when a book on it is picked.
          contentContainerStyle={{ paddingTop: 14, gap: SHELF_GAP, paddingBottom: Math.max(TAB_BAR_ROOM, sheetHeight || 300) + insets.bottom + 16 }}
        >
          {shelves.map((shelf) => (
            <View key={shelf.key} style={styles.shelf} onLayout={(e) => rows.current.set(shelf.key, e.nativeEvent.layout.y)}>
              <View style={styles.books}>
                {shelf.items.map((item) => {
                  const dimmed = picked !== null && item.key !== picked;
                  switch (item.kind) {
                    case 'face':
                      return (
                        <FaceBook key={item.key} book={item.book} lifted={item.key === picked} dimmed={dimmed} onPress={() => pick(item.key, shelf.key)} />
                      );
                    case 'spine':
                      return (
                        <Spine key={item.key} book={item.book} lifted={item.key === picked} dimmed={dimmed} onPress={() => pick(item.key, shelf.key)} />
                      );
                    case 'binder':
                      return (
                        <Binder
                          key={item.key}
                          folder={item.folder}
                          notes={item.notes}
                          dimmed={dimmed}
                          onPress={() => leave({ name: 'folder', folder: item.folder })}
                        />
                      );
                    case 'ghost':
                      return (
                        <View key={item.key} style={{ marginLeft: GHOST.before }}>
                          <GhostSlot label="Capture or add a lecture note" dimmed={dimmed} onPress={() => leave({ name: 'camera' })} />
                        </View>
                      );
                  }
                })}
              </View>
              <View style={styles.board}>
                {shelf.name !== '' && (
                  <>
                    <Text style={styles.label}>{shelf.name}</Text>
                    <Text style={styles.label}>{number(shelf.count)}</Text>
                  </>
                )}
              </View>
            </View>
          ))}
        </ScrollView>
      )}

      <Animated.View
        pointerEvents={open ? 'auto' : 'none'}
        accessibilityViewIsModal={open}
        accessibilityElementsHidden={!open}
        importantForAccessibility={open ? 'yes' : 'no-hide-descendants'}
        onLayout={(e) => setSheetHeight(e.nativeEvent.layout.height)}
        style={[
          styles.sheet,
          { paddingBottom: insets.bottom + 20 },
          { transform: [{ translateY: slide.interpolate({ inputRange: [0, 1], outputRange: [away, 0] }) }] },
        ]}
      >
        <View style={styles.grip} />
        {shown && (
          <>
            <View style={styles.about}>
              <View style={[styles.cover, { backgroundColor: clothOf(shown).cloth }]}>
                <Text numberOfLines={5} style={[styles.coverText, { color: clothOf(shown).ink }]}>
                  {shown.title}
                </Text>
              </View>
              <View style={styles.aboutText}>
                <Text numberOfLines={2} style={styles.title} accessibilityRole="header">
                  {shown.title}
                </Text>
                <Text numberOfLines={2} style={styles.meta}>
                  {metaOf(shown)}
                </Text>
              </View>
              <Pressable onPress={() => setPicked(null)} accessibilityRole="button" accessibilityLabel="Close" style={styles.close}>
                <Icon name="close" color={colors.ink} size={18} />
              </Pressable>
            </View>
            <View style={styles.chips}>
              {languageChips(shown).map((chip) => (
                <Chip key={chip.label} label={chip.label} color={chip.color} />
              ))}
            </View>
            <View style={styles.actions}>
              <Pressable
                onPress={() => leave({ name: 'reader', bookId: shown.id })}
                accessibilityRole="button"
                style={({ pressed }) => [styles.read, pressed && styles.pressed]}
              >
                <Text style={styles.readText}>Read</Text>
              </Pressable>
              <Pressable
                onPress={() => leave({ name: 'translate', bookId: shown.id })}
                accessibilityRole="button"
                style={({ pressed }) => [styles.translate, pressed && styles.pressed]}
              >
                <Text style={styles.translateText}>{shown.translations.length > 0 ? 'Translate again' : 'Translate'}</Text>
              </Pressable>
            </View>
            {!shown.sample && (
              <Pressable onPress={remove} accessibilityRole="button" style={({ pressed }) => [styles.remove, pressed && styles.pressed]}>
                <Icon name="trash" color={colors.soft} size={16} />
                <Text style={styles.removeText}>Remove from library</Text>
              </Pressable>
            )}
          </>
        )}
      </Animated.View>
    </Screen>
  );
}

/** The soft line under the sheet's title: who wrote it, how long it is, where the reader is, what there is to translate. */
function metaOf(book: Book): string {
  const parts: string[] = [];
  if (book.author) parts.push(book.author);
  parts.push(plural(book.pages, 'page', 'pages'));
  if (book.page !== undefined) parts.push(`page ${number(book.page)}`);
  if (book.characters !== undefined) parts.push(`${number(book.characters)} characters`);
  else if (!book.sample) parts.push('counting characters');
  return parts.join(' · ');
}

const styles = StyleSheet.create({
  pill: { height: 44, paddingHorizontal: 12, borderWidth: 1, borderColor: colors.line2, borderRadius: 22, justifyContent: 'center' },
  pillText: { fontFamily: fonts.medium, fontSize: 13, color: colors.ember },
  summary: { marginHorizontal: EDGE, fontFamily: fonts.sans, fontSize: 13, lineHeight: 20, color: colors.soft },
  problem: { marginHorizontal: EDGE, marginTop: 6, minHeight: 44, justifyContent: 'center' },
  problemText: { fontFamily: fonts.sans, fontSize: 13, lineHeight: 20, color: colors.ember },

  shelf: { height: SHELF },
  books: { flexDirection: 'row', alignItems: 'flex-end', gap: GAP, paddingHorizontal: EDGE, height: SHELF - 30 },
  board: {
    marginHorizontal: EDGE,
    height: 30,
    borderTopWidth: 1,
    borderTopColor: colors.line2,
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
  },
  label: { fontFamily: fonts.medium, fontSize: 11, letterSpacing: 1, textTransform: 'uppercase', color: colors.soft },

  empty: { paddingHorizontal: 16, paddingTop: 14, gap: 14 },
  emptyInner: { paddingHorizontal: 4 },
  emptyShelf: { height: 130, flexDirection: 'row', alignItems: 'flex-end', borderBottomWidth: 1, borderBottomColor: colors.line2 },
  emptyCap: { marginTop: 8, fontFamily: fonts.medium, fontSize: 12, lineHeight: 16, letterSpacing: 0.9, textTransform: 'uppercase', color: colors.soft },
  emptyWords: { marginTop: 8, marginHorizontal: 2 },
  emptyTitle: { ...text.lead, fontSize: 26, lineHeight: 30, marginBottom: 4 },
  emptyText: { fontFamily: fonts.sans, fontSize: 14, lineHeight: 20, color: colors.soft },
  disc: { width: 40, height: 40, borderRadius: 20, backgroundColor: colors.raised2, alignItems: 'center', justifyContent: 'center' },

  sheet: {
    position: 'absolute',
    left: 0,
    right: 0,
    bottom: 0,
    paddingTop: 10,
    paddingHorizontal: EDGE,
    backgroundColor: colors.raised,
    borderTopWidth: 1,
    borderColor: colors.line,
    borderTopLeftRadius: 24,
    borderTopRightRadius: 24,
  },
  grip: { alignSelf: 'center', width: 36, height: 4, borderRadius: 2, backgroundColor: colors.line2, marginBottom: 10 },
  about: { flexDirection: 'row', alignItems: 'flex-start', gap: 14, minHeight: 86 },
  cover: { width: 60, height: 86, borderRadius: 2, paddingVertical: 8, paddingHorizontal: 7, overflow: 'hidden', borderWidth: 1, borderColor: 'rgba(255,255,255,0.12)' },
  coverText: { fontFamily: fonts.serif, fontSize: 12, lineHeight: 13 },
  aboutText: { flex: 1, minWidth: 0, paddingTop: 2 },
  title: { fontFamily: fonts.serif, fontSize: 23, lineHeight: 26, color: colors.ink, marginBottom: 6 },
  meta: { fontFamily: fonts.sans, fontSize: 13, lineHeight: 20, color: colors.soft },
  close: { width: 44, height: 44, borderRadius: 22, marginTop: -4, marginRight: -8, backgroundColor: colors.raised2, alignItems: 'center', justifyContent: 'center' },
  chips: { flexDirection: 'row', flexWrap: 'wrap', gap: 8, marginVertical: 14 },
  actions: { flexDirection: 'row', gap: 10 },
  read: { flex: 1, height: 48, borderRadius: 24, backgroundColor: colors.ember, alignItems: 'center', justifyContent: 'center' },
  readText: { fontFamily: fonts.semibold, fontSize: 15, color: colors.onEmber },
  translate: { flex: 1, height: 48, borderRadius: 24, borderWidth: 1, borderColor: colors.line2, alignItems: 'center', justifyContent: 'center' },
  translateText: { fontFamily: fonts.medium, fontSize: 15, color: colors.ink },
  remove: { marginTop: 6, marginBottom: -8, height: 44, flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 8 },
  removeText: { fontFamily: fonts.sans, fontSize: 13, color: colors.soft },
  pressed: { opacity: 0.6 },
});
