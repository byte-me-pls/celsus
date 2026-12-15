import { useEffect, useState } from 'react';
import { Pressable, StyleSheet, Text, View } from 'react-native';

import { clothOf } from '../components/Spine';
import { languages } from '../languages';
import { countCharacters } from '../library';
import { useNav } from '../nav';
import { hasOwnKey } from '../provider';
import { pagesOf } from '../service';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Card, Primary, Radio, Screen, Secondary, Sub, number, text, useNotBuilt } from '../ui';

/** The languages offered at once, after the reader's own; the rest are behind "All languages". */
const offered = ['en', 'es', 'tr', 'ar'];
const rightToLeft = ['ar'];

/** Choose what a book is translated into and how, before starting. */
export function Translate({ bookId }: { bookId: string }) {
  const nav = useNav();
  const store = useStore();
  const { notice, tell } = useNotBuilt();
  const book = store.books.find((b) => b.id === bookId);

  const [target, setTarget] = useState(store.settings.target);
  const [uncounted, setUncounted] = useState(false);
  const [starting, setStarting] = useState(false);
  // Whether the reader's own provider is used; null until the secure storage has answered.
  const [own, setOwn] = useState<boolean | null>(null);

  // This screen is mounted afresh on coming back from the key screen, so asking once is enough.
  useEffect(() => {
    let alive = true;
    void hasOwnKey().then((has) => alive && setOwn(has));
    return () => {
      alive = false;
    };
  }, []);

  // Why a translation did not start is said once, here.
  const { problem, clearProblem } = store;
  useEffect(() => {
    if (!problem) return;
    tell(problem);
    clearProblem();
    // `tell` is made anew on every draw; the problem alone decides.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [problem, clearProblem]);

  // Coming back from "All languages" with another language chosen there.
  useEffect(() => setTarget(store.settings.target), [store.settings.target]);

  // A real book that was never counted is counted now, once, and the count kept with the book.
  const needsCount = !!book && !book.sample && book.characters === undefined;
  const { update } = store;
  useEffect(() => {
    if (!needsCount || !book) return;
    let stopped = false;
    countCharacters(book, () => stopped)
      .then((characters) => {
        if (characters !== null && !stopped) update(book.id, { characters });
      })
      .catch(() => {
        if (!stopped) setUncounted(true);
      });
    return () => {
      stopped = true;
    };
    // The count depends on the file alone, not on anything else kept about the book.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [needsCount, book?.id]);

  if (!book) {
    return (
      <Screen title="Start translation">
        <View style={styles.rule} />
        <Text style={text.lead}>This book is no longer on the shelf.</Text>
        <Sub>It may have been removed. Nothing was sent anywhere.</Sub>
        <Secondary label="Back" onPress={nav.back} />
      </Screen>
    );
  }

  const codes = [store.settings.target, ...offered.filter((c) => c !== store.settings.target)].slice(0, 4);
  const shown = codes.includes(target) ? codes : [target, ...codes.slice(0, 3)];
  const rows = shown.flatMap((code) => languages.filter((l) => l.code === code));
  const chosen = languages.find((l) => l.code === target);

  // Who would translate it: the reader's own key, Celsus's service when signed in, or the test provider.
  const via = own === null || store.account === undefined ? null : own ? 'own' : store.account ? 'service' : 'test';
  const needed = book.characters !== undefined ? pagesOf(book.characters) : null;
  const left = store.allowance ? pagesOf(store.allowance.freeLeft + store.allowance.boughtLeft) : null;

  const characters =
    book.characters !== undefined
      ? `${number(book.characters)} characters to translate`
      : uncounted
        ? 'characters could not be counted'
        : 'counting characters…';
  const facts = [`${number(book.pages)} ${book.pages === 1 ? 'page' : 'pages'}`, book.language, characters]
    .filter(Boolean)
    .join(' · ');

  return (
    <Screen
      title="Start translation"
      footer={
        <>
          <Primary
            label={`Translate to ${chosen?.name ?? target} · ${number(book.pages)} ${book.pages === 1 ? 'page' : 'pages'}`}
            disabled={starting || own === null}
            onPress={() => {
              if (book.sample) {
                tell('A sample book has no file behind it to translate. Add a PDF of your own.');
                return;
              }
              setStarting(true);
              void store.translate(book, target).then((started) => {
                setStarting(false);
                if (started) nav.go('translations');
              });
            }}
          />
          <Pressable onPress={() => nav.push({ name: 'key' })} accessibilityRole="button" style={styles.link}>
            <Text style={styles.linkText}>{own ? 'Change my own key' : 'Use my own key'}</Text>
          </Pressable>
        </>
      }
    >
      <Card style={styles.book}>
        <View style={[styles.cover, { backgroundColor: clothOf(book).cloth }]} />
        <View style={styles.bookText}>
          <Text numberOfLines={1} style={styles.bookTitle}>
            {book.title}
          </Text>
          <Text style={styles.bookFacts}>{facts}</Text>
        </View>
      </Card>

      <Text style={styles.cap} accessibilityRole="header">
        Translate into
      </Text>
      <Card>
        <View accessibilityRole="radiogroup" accessibilityLabel="Translate into">
          {rows.map((l, i) => (
            <Pressable
              key={l.code}
              onPress={() => setTarget(l.code)}
              accessibilityRole="radio"
              accessibilityState={{ selected: l.code === target }}
              style={[styles.row, i > 0 && styles.line]}
            >
              <Radio on={l.code === target} />
              <Text style={styles.rowLabel}>{l.own}</Text>
              <Text style={styles.note}>
                {[
                  l.own === l.name ? null : l.name,
                  l.code === store.settings.target ? 'Your language' : null,
                  rightToLeft.includes(l.code) ? 'right to left' : null,
                ]
                  .filter(Boolean)
                  .join(' · ')}
              </Text>
            </Pressable>
          ))}
        </View>
        <Pressable onPress={() => nav.push({ name: 'languages' })} accessibilityRole="button" style={[styles.row, styles.line]}>
          <Text style={[styles.rowLabel, { color: colors.ember }]}>All languages</Text>
          <Text style={styles.note}>{languages.length} languages</Text>
        </Pressable>
      </Card>

      <View style={styles.uses}>
        <Text style={styles.usesLabel}>Translated by</Text>
        <Text style={styles.usesValue}>
          {via === null ? '' : via === 'own' ? 'Your own key' : via === 'service' ? 'Celsus' : 'Test provider'}
        </Text>
      </View>
      {via === 'service' && (
        <>
          <View style={styles.uses}>
            <Text style={styles.usesLabel}>Pages this uses</Text>
            <Text style={styles.usesValue}>{needed === null ? '' : `about ${number(needed)}`}</Text>
          </View>
          <View style={styles.uses}>
            <Text style={styles.usesLabel}>Pages left</Text>
            <Text style={styles.usesValue}>{left === null ? '' : `about ${number(left)}`}</Text>
          </View>
          {needed !== null && left !== null && needed > left && (
            <Sub style={[styles.aside, { color: '#fab219' }]}>
              That is more than you have left. The translation stops when they run out; what is translated by then is
              kept.
            </Sub>
          )}
          <Sub style={styles.aside}>
            The PDF never leaves your phone. Only the text to translate is sent to Celsus, which passes it to the
            model and keeps none of it. Pages already translated are not counted again.
          </Sub>
        </>
      )}
      {via === 'test' && (
        <Sub style={styles.aside}>
          The test provider runs inside this app and translates nothing: it gives the text back with accents on its
          vowels, so you can see the page being rebuilt. Nothing leaves your phone. Sign in, or add your own key,
          for a real translation.
        </Sub>
      )}
      {via === 'own' && (
        <Sub style={styles.aside}>
          The PDF never leaves your phone. Only the text to translate is sent, to the address you gave, and the page
          is rebuilt here.
        </Sub>
      )}
      <Sub style={styles.aside}>Scanned pages are not read yet: a page that is a picture stays as it is.</Sub>
      {notice}
    </Screen>
  );
}

const styles = StyleSheet.create({
  rule: { height: StyleSheet.hairlineWidth, backgroundColor: colors.line2, marginTop: 12, marginBottom: 4 },
  book: { flexDirection: 'row', alignItems: 'center', gap: 14, paddingVertical: 12, paddingHorizontal: 14 },
  cover: { width: 40, height: 54, borderRadius: 2, borderWidth: 1, borderColor: 'rgba(255,255,255,0.1)' },
  bookText: { flex: 1, minWidth: 0 },
  bookTitle: { fontFamily: fonts.medium, fontSize: 15, lineHeight: 22, color: colors.ink },
  bookFacts: { fontFamily: fonts.sans, fontSize: 13, lineHeight: 20, color: colors.soft },
  cap: {
    marginTop: 6,
    marginLeft: 2,
    marginBottom: -4,
    fontFamily: fonts.medium,
    fontSize: 12,
    lineHeight: 16,
    letterSpacing: 0.9,
    textTransform: 'uppercase',
    color: colors.soft,
  },
  row: { flexDirection: 'row', alignItems: 'center', gap: 12, minHeight: 48, paddingHorizontal: 14 },
  line: { borderTopWidth: 1, borderTopColor: colors.raised2 },
  rowLabel: { flex: 1, fontFamily: fonts.sans, fontSize: 15, lineHeight: 20, color: colors.ink },
  note: { fontFamily: fonts.sans, fontSize: 13, color: colors.soft },
  uses: { flexDirection: 'row', alignItems: 'baseline', justifyContent: 'space-between', paddingHorizontal: 2, marginTop: 2 },
  usesLabel: { fontFamily: fonts.sans, fontSize: 14, lineHeight: 20, color: colors.ink2 },
  usesValue: { fontFamily: fonts.sans, fontSize: 14, lineHeight: 20, color: colors.soft },
  aside: { marginHorizontal: 2, marginTop: -6 },
  link: { height: 44, alignItems: 'center', justifyContent: 'center' },
  linkText: { fontFamily: fonts.medium, fontSize: 14, color: colors.ink2 },
});
