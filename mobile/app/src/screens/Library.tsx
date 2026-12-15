import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Animated, Easing, Pressable, ScrollView, StyleSheet, Text, View, useWindowDimensions } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';
import * as DocumentPicker from 'expo-document-picker';

import { Icon } from '../components/Icon';
import { BAR_REACH } from '../components/TabBar';
import { Spine, clothOf, sizeOf } from '../components/Spine';
import { type Book, addBook, countCharacters, explain, loadBooks, removeBook, saveBooks } from '../library';
import { colors, fonts } from '../theme';

const EDGE = 20;
const GAP = 3;
const SHEET = 264;

/** Stand the books on as many shelves as it takes: each holds what fits across the screen. */
function shelve(books: Book[], width: number): Book[][] {
  const shelves: Book[][] = [];
  let used = 0;
  for (const book of books) {
    const need = sizeOf(book).width + GAP;
    if (!shelves.length || used + need - GAP > width) {
      shelves.push([]);
      used = 0;
    }
    shelves[shelves.length - 1].push(book);
    used += need;
  }
  return shelves;
}

const number = (n: number) => n.toLocaleString('en-US');

export function Library({ onSheet }: { onSheet: (open: boolean) => void }) {
  const insets = useSafeAreaInsets();
  const { width } = useWindowDimensions();
  const [books, setBooks] = useState<Book[]>(loadBooks);
  const [picked, setPicked] = useState<string | null>(null);
  const [shown, setShown] = useState<Book | null>(null); // stays while the sheet slides away
  const [problem, setProblem] = useState<string | null>(null);
  const adding = useRef(false);
  const slide = useRef(new Animated.Value(0)).current;

  const selected = books.find((b) => b.id === picked) ?? null;
  const shelves = useMemo(() => shelve(books, width - EDGE * 2), [books, width]);

  useEffect(() => {
    if (selected) setShown(selected);
    onSheet(selected !== null);
    Animated.timing(slide, {
      toValue: selected ? 1 : 0,
      duration: 380,
      easing: Easing.bezier(0.2, 0.8, 0.2, 1),
      useNativeDriver: true,
    }).start();
  }, [selected, slide, onSheet]);

  // Count what there is to translate the first time a book is looked at, and remember it.
  useEffect(() => {
    if (!selected || selected.characters !== undefined) return;
    let stopped = false;
    countCharacters(selected, () => stopped)
      .then((characters) => {
        if (characters === null) return;
        setBooks((now) => {
          const next = now.map((b) => (b.id === selected.id ? { ...b, characters } : b));
          saveBooks(next);
          return next;
        });
      })
      .catch((error) => setProblem(explain(error)));
    return () => {
      stopped = true;
    };
    // Only a different book, or this one's count arriving, should start or stop a count.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selected?.id, selected?.characters]);

  const add = useCallback(async () => {
    if (adding.current) return;
    adding.current = true;
    setProblem(null);
    try {
      const result = await DocumentPicker.getDocumentAsync({ type: 'application/pdf', copyToCacheDirectory: true });
      if (result.canceled) return;
      const file = result.assets[0];
      const book = addBook(file.uri, file.name, books);
      setBooks((now) => [...now, book]);
    } catch (error) {
      setProblem(`That file could not be added. ${explain(error)}`);
    } finally {
      adding.current = false;
    }
  }, [books]);

  const remove = useCallback(() => {
    if (!selected) return;
    setPicked(null);
    setBooks((now) => removeBook(selected, now));
  }, [selected]);

  const pageTotal = books.reduce((sum, b) => sum + b.pages, 0);

  return (
    <View style={[styles.screen, { paddingTop: insets.top + 6 }]}>
      <View style={styles.header}>
        <Text style={styles.heading} accessibilityRole="header">
          Library
        </Text>
        <Pressable onPress={add} accessibilityRole="button" accessibilityLabel="Add PDF" style={styles.add}>
          <Icon name="plus" color={colors.onEmber} weight={2} />
        </Pressable>
      </View>
      <Text style={styles.summary}>
        {books.length === 0
          ? 'Nothing here yet'
          : `${number(books.length)} ${books.length === 1 ? 'book' : 'books'} · ${number(pageTotal)} pages`}
      </Text>
      {problem && <Text style={styles.problem}>{problem}</Text>}

      {books.length === 0 ? (
        <View style={styles.empty}>
          <View style={styles.emptyShelf} />
          <Text style={styles.emptyTitle}>Your shelf is empty</Text>
          <Text style={styles.emptyText}>
            Add a PDF, a book or lecture notes. It stays on this phone; only the text to translate ever leaves it.
          </Text>
          <Pressable onPress={add} accessibilityRole="button" style={styles.primary}>
            <Text style={styles.primaryText}>Add a PDF</Text>
          </Pressable>
        </View>
      ) : (
        <ScrollView contentContainerStyle={{ paddingTop: 26, paddingBottom: Math.max(SHEET, BAR_REACH + 16) + insets.bottom }}>
          {shelves.map((shelf, row) => (
            <View key={shelf[0].id} style={styles.shelf}>
              <View style={styles.books}>
                {shelf.map((book) => (
                  <Spine
                    key={book.id}
                    book={book}
                    lifted={book.id === picked}
                    dimmed={picked !== null && book.id !== picked}
                    onPress={() => setPicked(book.id === picked ? null : book.id)}
                  />
                ))}
              </View>
              <View style={styles.board}>
                {row === 0 && (
                  <>
                    <Text style={styles.label}>Books</Text>
                    <Text style={styles.label}>{number(books.length)}</Text>
                  </>
                )}
              </View>
            </View>
          ))}
        </ScrollView>
      )}

      <Animated.View
        pointerEvents={selected ? 'auto' : 'none'}
        accessibilityViewIsModal={selected !== null}
        style={[
          styles.sheet,
          { height: SHEET + insets.bottom, paddingBottom: insets.bottom + 20 },
          { transform: [{ translateY: slide.interpolate({ inputRange: [0, 1], outputRange: [SHEET + insets.bottom + 8, 0] }) }] },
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
                <Text numberOfLines={2} style={styles.title}>
                  {shown.title}
                </Text>
                <Text style={styles.meta}>
                  {number(shown.pages)} pages
                  {' · '}
                  {shown.characters === undefined ? 'counting what there is to translate' : `${number(shown.characters)} characters to translate`}
                </Text>
              </View>
              <Pressable onPress={() => setPicked(null)} accessibilityRole="button" accessibilityLabel="Close" style={styles.close}>
                <Icon name="close" color={colors.ink} size={18} />
              </Pressable>
            </View>
            <View style={styles.chips}>
              <Text style={styles.chip}>Not translated</Text>
            </View>
            <Pressable onPress={remove} accessibilityRole="button" style={styles.secondary}>
              <Text style={styles.secondaryText}>Remove from library</Text>
            </Pressable>
          </>
        )}
      </Animated.View>
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: colors.black },
  header: { flexDirection: 'row', alignItems: 'center', paddingLeft: EDGE, paddingRight: 16 },
  heading: { flex: 1, fontFamily: fonts.serif, fontSize: 36, lineHeight: 48, letterSpacing: -0.3, color: colors.ink },
  add: { width: 44, height: 44, borderRadius: 22, backgroundColor: colors.ember, alignItems: 'center', justifyContent: 'center' },
  summary: { marginLeft: EDGE, fontFamily: fonts.sans, fontSize: 13, lineHeight: 20, color: colors.soft },
  problem: { marginHorizontal: EDGE, marginTop: 10, fontFamily: fonts.sans, fontSize: 13, lineHeight: 20, color: colors.ember },

  shelf: { marginBottom: 18 },
  books: { flexDirection: 'row', alignItems: 'flex-end', gap: GAP, paddingHorizontal: EDGE, minHeight: 156 },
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

  empty: { flex: 1, paddingHorizontal: EDGE, paddingTop: 150 },
  emptyShelf: { height: 1, backgroundColor: colors.line2, marginBottom: 28 },
  emptyTitle: { fontFamily: fonts.serif, fontSize: 28, lineHeight: 34, color: colors.ink },
  emptyText: { marginTop: 8, fontFamily: fonts.sans, fontSize: 15, lineHeight: 22, color: colors.soft },
  primary: { marginTop: 24, height: 48, borderRadius: 24, backgroundColor: colors.ember, alignItems: 'center', justifyContent: 'center' },
  primaryText: { fontFamily: fonts.semibold, fontSize: 15, color: colors.onEmber },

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
  about: { flexDirection: 'row', alignItems: 'flex-start', gap: 14, height: 86 },
  cover: { width: 60, height: 86, borderRadius: 2, paddingVertical: 8, paddingHorizontal: 7, overflow: 'hidden', borderWidth: 1, borderColor: 'rgba(255,255,255,0.12)' },
  coverText: { fontFamily: fonts.serif, fontSize: 12, lineHeight: 13 },
  aboutText: { flex: 1, paddingTop: 2 },
  title: { fontFamily: fonts.serif, fontSize: 23, lineHeight: 26, color: colors.ink, marginBottom: 6 },
  meta: { fontFamily: fonts.sans, fontSize: 13, lineHeight: 20, color: colors.soft },
  close: { width: 44, height: 44, borderRadius: 22, marginTop: -4, marginRight: -8, backgroundColor: colors.raised2, alignItems: 'center', justifyContent: 'center' },
  chips: { flexDirection: 'row', gap: 8, marginVertical: 14 },
  chip: {
    height: 28,
    lineHeight: 26,
    paddingHorizontal: 10,
    borderWidth: 1,
    borderColor: colors.line,
    borderRadius: 14,
    fontFamily: fonts.medium,
    fontSize: 12,
    color: colors.soft,
  },
  secondary: { height: 48, borderRadius: 24, borderWidth: 1, borderColor: colors.line2, alignItems: 'center', justifyContent: 'center' },
  secondaryText: { fontFamily: fonts.medium, fontSize: 15, color: colors.ink },
});
