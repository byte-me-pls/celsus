import { type ReactNode, useEffect, useRef } from 'react';
import { Animated, Easing, Pressable, StyleSheet, Text, type TextStyle, View } from 'react-native';

import type { Book } from '../library';
import { cloths, fonts } from '../theme';
import { tagOf } from './BookInfo';

/** How wide and tall a book stands on the shelf: thicker with more pages, and no two quite the same height. */
export function sizeOf(book: Book): { width: number; height: number } {
  const width = Math.round(Math.min(56, Math.max(44, 42 + book.pages / 40)));
  const height = 134 + ((book.addedAt + book.cloth * 7) % 5) * 4;
  return { width, height };
}

export function clothOf(book: Book) {
  return cloths[book.cloth % cloths.length];
}

/** The picked book rises a little and the others fade, as the design moves them. */
export function useLift(lifted: boolean, dimmed: boolean) {
  const lift = useRef(new Animated.Value(lifted ? 1 : 0)).current;
  const dim = useRef(new Animated.Value(dimmed ? 1 : 0)).current;
  useEffect(() => {
    Animated.timing(lift, { toValue: lifted ? 1 : 0, duration: 350, easing: Easing.bezier(0.2, 0.8, 0.2, 1), useNativeDriver: true }).start();
  }, [lifted, lift]);
  useEffect(() => {
    Animated.timing(dim, { toValue: dimmed ? 1 : 0, duration: 300, useNativeDriver: true }).start();
  }, [dimmed, dim]);
  return {
    opacity: dim.interpolate({ inputRange: [0, 1], outputRange: [1, 0.35] }),
    transform: [{ translateY: lift.interpolate({ inputRange: [0, 1], outputRange: [0, -12] }) }],
  };
}

/**
 * Text running down a spine. React Native cannot set type vertically, so this is a box as long as the run is
 * tall, turned on its centre.
 */
export function Turned({ width, run, style, children }: { width: number; run: number; style: TextStyle; children: ReactNode }) {
  return (
    <View style={{ width, height: run }}>
      <View style={[styles.turned, { width: run, height: width, left: (width - run) / 2, top: (run - width) / 2 }]}>
        <Text numberOfLines={2} style={style}>
          {children}
        </Text>
      </View>
    </View>
  );
}

type Props = { book: Book; lifted: boolean; dimmed: boolean; onPress: () => void };

/** A book seen from its spine: the title running down it, and at its foot the languages it has been put into. */
export function Spine({ book, lifted, dimmed, onPress }: Props) {
  const { width, height } = sizeOf(book);
  const { cloth, ink } = clothOf(book);
  const moved = useLift(lifted, dimmed);
  const tag = tagOf(book);
  // What is left for the title: the height less the edges, the two rules, the tag and the gaps between them.
  const run = height - 56;
  return (
    <Animated.View style={moved}>
      <Pressable
        onPress={onPress}
        accessibilityRole="button"
        accessibilityState={{ selected: lifted }}
        accessibilityLabel={[book.title, book.author].filter(Boolean).join(', ')}
        style={[styles.spine, { width, height, backgroundColor: cloth }]}
      >
        <View style={[styles.rule, { backgroundColor: ink }]} />
        <Turned width={width - 2} run={run} style={{ ...styles.title, color: ink }}>
          {book.title}
        </Turned>
        <View style={[styles.rule, { backgroundColor: ink }]} />
        <Text numberOfLines={1} style={[styles.tag, { color: ink }]}>
          {tag}
        </Text>
      </Pressable>
    </Animated.View>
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
    paddingBottom: 9,
    alignItems: 'center',
    justifyContent: 'space-between',
  },
  rule: { alignSelf: 'stretch', marginHorizontal: 8, height: 1, opacity: 0.4 },
  turned: { position: 'absolute', justifyContent: 'center', paddingVertical: 4, transform: [{ rotate: '90deg' }] },
  title: { fontFamily: fonts.serif, fontSize: 15, lineHeight: 17 },
  tag: { height: 10, fontFamily: fonts.semibold, fontSize: 10, lineHeight: 10, letterSpacing: 0.4, includeFontPadding: false },
});
