/** What stands on a shelf besides spines: the book being read, face out; a binder of notes; the slot to add one. */
import { Animated, Pressable, StyleSheet, Text, View } from 'react-native';

import type { Book } from '../library';
import { colors, fonts } from '../theme';
import { binderColor, plural } from './BookInfo';
import { Icon } from './Icon';
import { Turned, clothOf, useLift } from './Spine';

export const FACE = { width: 108, height: 150, after: 10 };
export const GHOST = { width: 48, height: 150, before: 4 };
const BINDER_HEIGHT = 150;

/** How much of the book has been read, 0 to 100. */
export function readPercent(book: Book): number {
  if (!book.page || book.pages <= 0) return 0;
  return Math.max(0, Math.min(100, Math.round((book.page / book.pages) * 100)));
}

type Lift = { lifted: boolean; dimmed: boolean; onPress: () => void };

/** The book being read stands with its cover to the room, and shows how far the reader has got. */
export function FaceBook({ book, lifted, dimmed, onPress }: { book: Book } & Lift) {
  const { cloth, ink } = clothOf(book);
  const moved = useLift(lifted, dimmed);
  const read = readPercent(book);
  return (
    <Animated.View style={[{ marginRight: FACE.after }, moved]}>
      <Pressable
        onPress={onPress}
        accessibilityRole="button"
        accessibilityState={{ selected: lifted }}
        accessibilityLabel={`${[book.title, book.author].filter(Boolean).join(', ')}, ${read}% read`}
        style={[styles.face, { backgroundColor: cloth }]}
      >
        {book.author !== undefined && (
          <Text numberOfLines={2} style={[styles.faceAuthor, { color: ink }]}>
            {book.author}
          </Text>
        )}
        <View style={[styles.faceRule, { backgroundColor: ink }]} />
        <Text numberOfLines={4} style={[styles.faceTitle, { color: ink }]}>
          {book.title}
        </Text>
        <View style={styles.faceRead}>
          <View style={styles.faceTrack}>
            <View style={[styles.faceFill, { width: `${read}%` }]} />
          </View>
          <Text style={[styles.facePercent, { color: ink }]}>{read}%</Text>
        </View>
      </Pressable>
    </Animated.View>
  );
}

/** Wider for a fuller folder, within what the design allows. */
export function binderWidth(notes: number): number {
  return 50 + Math.min(3, Math.floor(notes / 3)) * 2;
}

/** A folder of lecture notes: a dark binder with a coloured label and the number of notes in it. */
export function Binder({ folder, notes, dimmed, onPress }: { folder: string; notes: number; dimmed: boolean; onPress: () => void }) {
  const width = binderWidth(notes);
  const moved = useLift(false, dimmed);
  return (
    <Animated.View style={moved}>
      <Pressable
        onPress={onPress}
        accessibilityRole="button"
        accessibilityLabel={`${folder}, ${plural(notes, 'note', 'notes')}`}
        style={[styles.binder, { width }]}
      >
        <View style={[styles.binderLabel, { backgroundColor: binderColor(folder) }]} />
        <Turned width={width - 2} run={BINDER_HEIGHT - 61} style={styles.binderTitle}>
          {folder}
        </Turned>
        <View style={styles.badge}>
          <Text style={styles.badgeText}>{notes}</Text>
        </View>
      </Pressable>
    </Animated.View>
  );
}

/** The dashed outline of a book that is not there yet. */
export function GhostSlot({
  label,
  dimmed = false,
  width = GHOST.width,
  height = GHOST.height,
  onPress,
}: {
  label: string;
  dimmed?: boolean;
  width?: number;
  height?: number;
  onPress: () => void;
}) {
  const moved = useLift(false, dimmed);
  return (
    <Animated.View style={moved}>
      {/* Android draws a dashed border only when all four sides have one, so the bottom side is drawn and cut off. */}
      <Pressable onPress={onPress} accessibilityRole="button" accessibilityLabel={label} style={{ width, height, overflow: 'hidden' }}>
        <View style={[styles.ghost, { height: height + 4 }]} />
        <View style={styles.ghostMark}>
          <Icon name="plus" color={colors.soft} size={20} />
        </View>
      </Pressable>
    </Animated.View>
  );
}

const styles = StyleSheet.create({
  face: {
    width: FACE.width,
    height: FACE.height,
    paddingTop: 12,
    paddingHorizontal: 12,
    paddingBottom: 11,
    borderTopLeftRadius: 3,
    borderTopRightRadius: 3,
    borderWidth: 1,
    borderBottomWidth: 0,
    borderColor: 'rgba(255,255,255,0.08)',
  },
  faceAuthor: { fontFamily: fonts.semibold, fontSize: 9, lineHeight: 12, letterSpacing: 0.8, textTransform: 'uppercase' },
  faceRule: { marginVertical: 8, height: 1, opacity: 0.4 },
  faceTitle: { flex: 1, fontFamily: fonts.serif, fontSize: 20, lineHeight: 21 },
  faceRead: { flexDirection: 'row', alignItems: 'center', gap: 8 },
  faceTrack: { flex: 1, height: 2, backgroundColor: 'rgba(246,232,210,0.28)' },
  faceFill: { height: 2, backgroundColor: colors.ember },
  facePercent: { fontFamily: fonts.semibold, fontSize: 10, lineHeight: 12 },

  binder: {
    height: BINDER_HEIGHT,
    paddingTop: 10,
    paddingBottom: 9,
    alignItems: 'center',
    justifyContent: 'space-between',
    backgroundColor: colors.raised,
    borderTopLeftRadius: 3,
    borderTopRightRadius: 3,
    borderWidth: 1,
    borderBottomWidth: 0,
    borderColor: colors.line2,
  },
  binderLabel: { alignSelf: 'stretch', marginHorizontal: 8, height: 3, borderRadius: 2 },
  binderTitle: { fontFamily: fonts.medium, fontSize: 11, lineHeight: 14, color: colors.ink },
  badge: { minWidth: 22, height: 22, paddingHorizontal: 5, borderRadius: 11, backgroundColor: colors.line, alignItems: 'center', justifyContent: 'center' },
  badgeText: { fontFamily: fonts.semibold, fontSize: 11, lineHeight: 14, color: colors.ink },

  ghost: { borderWidth: 1, borderStyle: 'dashed', borderColor: colors.line2, borderRadius: 3 },
  ghostMark: { position: 'absolute', left: 0, right: 0, top: 0, bottom: 0, alignItems: 'center', justifyContent: 'center' },
});
