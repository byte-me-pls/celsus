import { Pressable, StyleSheet, Text, View } from 'react-native';

import type { Book } from '../library';
import { cloths, fonts } from '../theme';

/** How wide and tall a book stands on the shelf: thicker with more pages, and no two quite the same height. */
export function sizeOf(book: Book): { width: number; height: number } {
  const width = Math.round(Math.min(56, Math.max(40, 38 + book.pages / 40)));
  const height = 134 + ((book.addedAt + book.cloth * 7) % 5) * 4;
  return { width, height };
}

export function clothOf(book: Book) {
  return cloths[book.cloth % cloths.length];
}

type Props = { book: Book; lifted: boolean; dimmed: boolean; onPress: () => void };

/** A book seen from its spine, with the title running down it. */
export function Spine({ book, lifted, dimmed, onPress }: Props) {
  const { width, height } = sizeOf(book);
  const { cloth, ink } = clothOf(book);
  const run = height - 50; // what is left for the title between the two rules
  return (
    <Pressable
      onPress={onPress}
      accessibilityRole="button"
      accessibilityLabel={`${book.title}, ${book.pages} pages`}
      style={[
        styles.spine,
        { width, height, backgroundColor: cloth, opacity: dimmed ? 0.35 : 1, transform: [{ translateY: lifted ? -12 : 0 }] },
      ]}
    >
      <View style={[styles.rule, { backgroundColor: ink }]} />
      <View style={{ width, height: run }}>
        {/* A box as long as the spine is tall, turned on its centre so the title reads downwards. */}
        <View style={[styles.turned, { width: run, height: width, left: (width - run) / 2 - 1, top: (run - width) / 2 }]}>
          <Text numberOfLines={2} style={[styles.title, { color: ink }]}>
            {book.title}
          </Text>
        </View>
      </View>
      <View style={[styles.rule, { backgroundColor: ink }]} />
    </Pressable>
  );
}

const styles = StyleSheet.create({
  spine: {
    borderTopLeftRadius: 3,
    borderTopRightRadius: 3,
    borderWidth: 1,
    borderBottomWidth: 0,
    borderColor: 'rgba(255,255,255,0.08)',
    paddingTop: 10,
    paddingBottom: 20,
    alignItems: 'center',
    justifyContent: 'space-between',
  },
  rule: { alignSelf: 'stretch', marginHorizontal: 8, height: StyleSheet.hairlineWidth * 2, opacity: 0.4 },
  turned: { position: 'absolute', justifyContent: 'center', paddingVertical: 4, transform: [{ rotate: '90deg' }] },
  title: { fontFamily: fonts.serif, fontSize: 15, lineHeight: 17 },
});
