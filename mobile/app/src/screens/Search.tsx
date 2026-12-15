import { useMemo, useState } from 'react';
import { Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { foldersOf, folderOf, plural } from '../components/BookInfo';
import { Icon } from '../components/Icon';
import type { Book } from '../library';
import { type Route, useNav } from '../nav';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Cap, Card, Field, Row, Segmented, text, useNotBuilt } from '../ui';

/**
 * The letters of a string with case and accents taken off, one for one, so that "miserables" finds
 * "Misérables" and a match's place in the folded letters is its place in the original.
 */
function fold(s: string): string[] {
  return Array.from(s, (c) => c.normalize('NFD').charAt(0).toLowerCase().charAt(0) || c);
}

/** Where `needle` first stands in `hay`, counted in letters, or -1. */
function find(hay: string[], needle: string[]): number {
  if (needle.length === 0) return -1;
  for (let i = 0; i + needle.length <= hay.length; i++) {
    let j = 0;
    while (j < needle.length && hay[i + j] === needle[j]) j++;
    if (j === needle.length) return i;
  }
  return -1;
}

type Hit = {
  key: string;
  /** The line shown, cut around the letters that matched. */
  before: string;
  match: string;
  after: string;
  sub: string;
  route: Route;
};

function cut(label: string, needle: string[]): { before: string; match: string; after: string } | null {
  const at = find(fold(label), needle);
  if (at < 0) return null;
  const letters = Array.from(label);
  return {
    before: letters.slice(0, at).join(''),
    match: letters.slice(at, at + needle.length).join(''),
    after: letters.slice(at + needle.length).join(''),
  };
}

function search(books: Book[], query: string): Hit[] {
  const needle = fold(query.trim());
  if (needle.length === 0) return [];
  const hits: Hit[] = [];
  for (const { folder, notes } of foldersOf(books)) {
    const found = cut(folder, needle);
    if (found) hits.push({ key: `folder ${folder}`, ...found, sub: `Folder · ${plural(notes.length, 'note', 'notes')}`, route: { name: 'folder', folder } });
  }
  for (const book of books) {
    const pages = plural(book.pages, 'page', 'pages');
    const route: Route = { name: 'reader', bookId: book.id };
    const where = book.kind === 'note' ? `${folderOf(book)} folder` : book.author;
    const inTitle = cut(book.title, needle);
    if (inTitle) {
      hits.push({ key: book.id, ...inTitle, sub: [where, pages].filter(Boolean).join(' · '), route });
      continue;
    }
    // Found by its author: the author's name is the line that carries the match.
    const inAuthor = book.author ? cut(book.author, needle) : null;
    if (inAuthor) hits.push({ key: book.id, ...inAuthor, sub: `${book.title} · ${pages}`, route });
  }
  return hits;
}

export function Search() {
  const insets = useSafeAreaInsets();
  const nav = useNav();
  const { books } = useStore();
  const { notice, say } = useNotBuilt();
  const [query, setQuery] = useState('');

  const hits = useMemo(() => search(books, query), [books, query]);
  const asked = query.trim().length > 0;

  return (
    <View style={[styles.screen, { paddingTop: insets.top + 6 }]}>
      <View style={styles.header}>
        <Pressable onPress={nav.back} accessibilityRole="button" accessibilityLabel="Back to library" style={styles.back}>
          <Icon name="back" color={colors.ink} size={22} />
        </Pressable>
        <View style={styles.fieldBox}>
          <Field
            value={query}
            onChangeText={setQuery}
            autoFocus
            autoCorrect={false}
            autoCapitalize="none"
            returnKeyType="search"
            clearButtonMode="while-editing"
            placeholder="Titles, authors, folders"
            accessibilityLabel="Search library"
            style={styles.field}
          />
          <View style={styles.glass} pointerEvents="none">
            <Icon name="search" color={colors.soft} size={20} weight={1.7} />
          </View>
        </View>
      </View>

      <ScrollView keyboardShouldPersistTaps="handled" contentContainerStyle={[styles.body, { paddingBottom: insets.bottom + 24 }]}>
        {/* Which text to look in only matters once the text of books can be searched, so the switch says that. */}
        <Segmented
          label="Search in"
          options={[
            { value: 'translation', label: 'In translation' },
            { value: 'original', label: 'In original' },
          ]}
          value="translation"
          onChange={() => say('Searching inside the text of books')}
        />

        {!asked ? (
          <Text style={[text.soft, styles.hint]}>
            {books.length === 0 ? 'There is nothing in the library to search yet.' : 'Type part of a title, an author or a folder.'}
          </Text>
        ) : (
          <>
            <Cap>In titles · {hits.length}</Cap>
            {hits.length === 0 ? (
              <View style={styles.none}>
                <View style={styles.rule} />
                <Text style={text.lead}>Nothing found</Text>
                <Text style={[text.soft, styles.noneText]}>No title, author or folder in your library has "{query.trim()}" in it.</Text>
              </View>
            ) : (
              <Card>
                {hits.map((hit, i) => (
                  <Pressable
                    key={hit.key}
                    onPress={() => nav.push(hit.route)}
                    accessibilityRole="button"
                    style={({ pressed }) => [styles.row, i > 0 && styles.rowLine, pressed && styles.pressed]}
                  >
                    <View style={styles.rowText}>
                      <Text style={styles.rowLabel}>
                        {hit.before}
                        <Text style={styles.match}>{hit.match}</Text>
                        {hit.after}
                      </Text>
                      <Text style={styles.sub}>{hit.sub}</Text>
                    </View>
                    <Icon name="chevron" color={colors.soft} size={18} />
                  </Pressable>
                ))}
              </Card>
            )}

            <Cap>In text</Cap>
            <Card>
              <Row
                first
                minHeight={64}
                label="Search inside the books"
                sub="Only titles, authors and folders are searched so far"
                chevron
                onPress={() => say('Searching inside the text of books')}
              />
            </Card>
          </>
        )}
      </ScrollView>
      {notice}
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: colors.black },
  header: { flexDirection: 'row', alignItems: 'center', gap: 4, paddingLeft: 8, paddingRight: 16, minHeight: 48 },
  back: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' },
  fieldBox: { flex: 1, justifyContent: 'center' },
  field: { paddingLeft: 44, borderRadius: 24 },
  glass: { position: 'absolute', left: 14 },
  body: { paddingHorizontal: 16, paddingTop: 14, gap: 14 },
  hint: { marginHorizontal: 2, fontSize: 14, lineHeight: 20 },

  row: { flexDirection: 'row', alignItems: 'center', gap: 12, minHeight: 52, paddingVertical: 6, paddingHorizontal: 14 },
  rowLine: { borderTopWidth: 1, borderTopColor: colors.raised2 },
  rowText: { flex: 1, minWidth: 0 },
  rowLabel: { fontFamily: fonts.sans, fontSize: 15, lineHeight: 20, color: colors.ink },
  match: { fontFamily: fonts.semibold, color: colors.ember },
  sub: { fontFamily: fonts.sans, fontSize: 13, lineHeight: 18, color: colors.soft },
  pressed: { opacity: 0.6 },

  none: { paddingHorizontal: 4, paddingTop: 24 },
  rule: { height: 1, backgroundColor: colors.line2, marginBottom: 28 },
  noneText: { marginTop: 8, fontSize: 15, lineHeight: 22 },
});
