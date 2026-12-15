/**
 * The pieces every screen is built from, with the measures of the design: cards of rows, captions, the two
 * buttons, the segmented switch, the progress bar, the field.
 */
import { type ReactNode, useEffect, useRef, useState } from 'react';
import {
  Animated,
  Pressable,
  ScrollView,
  type StyleProp,
  StyleSheet,
  Switch,
  Text,
  TextInput,
  type TextInputProps,
  type TextStyle,
  View,
  type ViewStyle,
} from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { Icon } from './components/Icon';
import { useNav } from './nav';
import { colors, fonts } from './theme';

/** The room the floating tab bar takes at the bottom of a tab's screen. */
export const TAB_BAR_ROOM = 64 + 26 + 16;

type ScreenProps = {
  /** A tab's own screen: a large serif heading and no way back. */
  heading?: string;
  /** A pushed screen: a back arrow with a smaller title, and an optional line under it. */
  title?: string;
  subtitle?: string;
  /** What stands at the right end of the header. */
  right?: ReactNode;
  /** Leave room under the content for the tab bar. */
  tabs?: boolean;
  /** Set to false for a screen that lays out its own body instead of scrolling. */
  scroll?: boolean;
  /** Pinned under the scrolling content, above the bottom edge: usually the screen's main button. */
  footer?: ReactNode;
  children: ReactNode;
};

/** The frame of a screen: black ground, safe edges, the header. */
export function Screen({ heading, title, subtitle, right, tabs, scroll = true, footer, children }: ScreenProps) {
  const insets = useSafeAreaInsets();
  const nav = useNav();
  const bottom = (tabs ? TAB_BAR_ROOM : 16) + insets.bottom;
  return (
    <View style={[styles.screen, { paddingTop: insets.top + 6 }]}>
      {heading !== undefined && (
        <View style={styles.headingRow}>
          <Text style={styles.heading} accessibilityRole="header" numberOfLines={1}>
            {heading}
          </Text>
          {right}
        </View>
      )}
      {title !== undefined && (
        <View style={styles.titleRow}>
          <Pressable onPress={nav.back} accessibilityRole="button" accessibilityLabel="Back" style={styles.backButton}>
            <Icon name="back" color={colors.ink} size={22} />
          </Pressable>
          <View style={styles.titleText}>
            <Text style={styles.title} accessibilityRole="header" numberOfLines={1}>
              {title}
            </Text>
            {subtitle !== undefined && (
              <Text style={styles.subtitle} numberOfLines={1}>
                {subtitle}
              </Text>
            )}
          </View>
          {right}
        </View>
      )}
      {scroll ? (
        <ScrollView
          keyboardShouldPersistTaps="handled"
          contentContainerStyle={[styles.body, { paddingBottom: footer ? 16 : bottom }]}
        >
          {children}
        </ScrollView>
      ) : (
        <View style={{ flex: 1 }}>{children}</View>
      )}
      {footer && <View style={[styles.footer, { paddingBottom: bottom }]}>{footer}</View>}
    </View>
  );
}

/** A round 44-point button holding an icon or a short mark, for the right end of a header. */
export function RoundButton({
  label,
  onPress,
  accent,
  children,
}: {
  label: string;
  onPress: () => void;
  accent?: boolean;
  children: ReactNode;
}) {
  return (
    <Pressable
      onPress={onPress}
      accessibilityRole="button"
      accessibilityLabel={label}
      style={[styles.round, { backgroundColor: accent ? colors.ember : colors.raised }]}
    >
      {children}
    </Pressable>
  );
}

/** A small uppercase caption over a card. */
export function Cap({ children }: { children: ReactNode }) {
  return (
    <Text style={styles.cap} accessibilityRole="header">
      {children}
    </Text>
  );
}

/** A bordered group of rows. Rows after the first get a line above them. */
export function Card({ children, style }: { children: ReactNode; style?: StyleProp<ViewStyle> }) {
  return <View style={[styles.card, style]}>{children}</View>;
}

type RowProps = {
  label: string;
  /** A second, softer line under the label. */
  sub?: string;
  /** Colour of the second line, when it is a warning. */
  subColor?: string;
  /** Soft text at the right end. */
  end?: string;
  /** Show an arrow at the right end: the row leads somewhere. */
  chevron?: boolean;
  /** Something of your own at the left (an avatar, a radio mark) or at the right (a switch, a button). */
  left?: ReactNode;
  right?: ReactNode;
  first?: boolean;
  onPress?: () => void;
  minHeight?: number;
};

export function Row({ label, sub, subColor, end, chevron, left, right, first, onPress, minHeight = 52 }: RowProps) {
  const inside = (
    <>
      {left}
      <View style={styles.rowText}>
        <Text style={styles.rowLabel}>{label}</Text>
        {sub !== undefined && <Text style={[styles.sub, subColor ? { color: subColor } : null]}>{sub}</Text>}
      </View>
      {end !== undefined && <Text style={styles.end}>{end}</Text>}
      {right}
      {chevron && <Icon name="chevron" color={colors.soft} size={18} />}
    </>
  );
  const style = [styles.row, { minHeight }, !first && styles.rowLine];
  return onPress ? (
    <Pressable onPress={onPress} accessibilityRole="button" style={({ pressed }) => [style, pressed && styles.pressed]}>
      {inside}
    </Pressable>
  ) : (
    <View style={style}>{inside}</View>
  );
}

/** The app's switch, in its colours. */
export function Toggle({ value, onChange, label }: { value: boolean; onChange: (value: boolean) => void; label: string }) {
  return (
    <Switch
      value={value}
      onValueChange={onChange}
      accessibilityLabel={label}
      trackColor={{ false: colors.line, true: colors.ember }}
      thumbColor={colors.ink}
    />
  );
}

/** A radio mark, for the left of a row. */
export function Radio({ on }: { on: boolean }) {
  return <View style={[styles.radio, on && styles.radioOn]}>{on && <View style={styles.radioDot} />}</View>;
}

/** Soft, small running text. */
export function Sub({ children, style }: { children: ReactNode; style?: StyleProp<TextStyle> }) {
  return <Text style={[styles.sub, style]}>{children}</Text>;
}

type ButtonProps = { label: string; onPress: () => void; disabled?: boolean; style?: StyleProp<ViewStyle> };

/** The one thing to do on a screen. */
export function Primary({ label, onPress, disabled, style }: ButtonProps) {
  return (
    <Pressable
      onPress={onPress}
      disabled={disabled}
      accessibilityRole="button"
      accessibilityState={{ disabled: !!disabled }}
      style={({ pressed }) => [styles.primary, (pressed || disabled) && styles.pressed, style]}
    >
      <Text style={styles.primaryText}>{label}</Text>
    </Pressable>
  );
}

/** Something else that can be done. */
export function Secondary({ label, onPress, disabled, style }: ButtonProps) {
  return (
    <Pressable
      onPress={onPress}
      disabled={disabled}
      accessibilityRole="button"
      accessibilityState={{ disabled: !!disabled }}
      style={({ pressed }) => [styles.secondary, (pressed || disabled) && styles.pressed, style]}
    >
      <Text style={styles.secondaryText}>{label}</Text>
    </Pressable>
  );
}

/** A choice between a few things, shown side by side. */
export function Segmented<T extends string>({
  label,
  options,
  value,
  onChange,
  style,
}: {
  label: string;
  options: { value: T; label: string }[];
  value: T;
  onChange: (value: T) => void;
  style?: StyleProp<ViewStyle>;
}) {
  return (
    <View accessibilityRole="radiogroup" accessibilityLabel={label} style={[styles.segments, style]}>
      {options.map((option) => {
        const on = option.value === value;
        return (
          <Pressable
            key={option.value}
            onPress={() => onChange(option.value)}
            accessibilityRole="radio"
            accessibilityState={{ selected: on }}
            style={[styles.segment, on && styles.segmentOn]}
          >
            <Text numberOfLines={1} style={[styles.segmentText, { color: on ? colors.ink : colors.soft }]}>
              {option.label}
            </Text>
          </Pressable>
        );
      })}
    </View>
  );
}

/** How far along something is, from 0 to 100. */
export function Bar({ percent, style }: { percent: number; style?: StyleProp<ViewStyle> }) {
  return (
    <View style={[styles.bar, style]} accessibilityRole="progressbar" accessibilityValue={{ min: 0, max: 100, now: Math.round(percent) }}>
      <View style={[styles.barFill, { width: `${Math.max(0, Math.min(100, percent))}%` }]} />
    </View>
  );
}

/** A line of text to type into. */
export function Field(props: TextInputProps) {
  return <TextInput placeholderTextColor={colors.soft} selectionColor={colors.ember} {...props} style={[styles.field, props.style]} />;
}

/** A small outlined label, such as a language and how far its translation has got. */
export function Chip({ label, color = colors.soft }: { label: string; color?: string }) {
  return (
    <View style={styles.chip}>
      <Text style={[styles.chipText, { color }]}>{label}</Text>
    </View>
  );
}

/**
 * For things the design shows that are not built yet. `say('Translating')` slides up a line reading
 * "Translating is not built yet." for a few seconds. Render `notice` once, at the end of the screen.
 *
 *     const { notice, say } = useNotBuilt();
 *     <Primary label="Start" onPress={() => say('Translating')} />
 *     {notice}
 */
export function useNotBuilt(): { notice: ReactNode; say: (what: string) => void; tell: (sentence: string) => void } {
  const insets = useSafeAreaInsets();
  const [text, setText] = useState<string | null>(null);
  const shown = useRef(new Animated.Value(0)).current;
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  useEffect(() => () => void (timer.current && clearTimeout(timer.current)), []);

  const tell = (sentence: string) => {
    setText(sentence);
    Animated.timing(shown, { toValue: 1, duration: 180, useNativeDriver: true }).start();
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => {
      Animated.timing(shown, { toValue: 0, duration: 220, useNativeDriver: true }).start(() => setText(null));
    }, 2600);
  };

  const notice = text ? (
    <Animated.View
      pointerEvents="none"
      accessibilityLiveRegion="polite"
      style={[
        styles.notice,
        { bottom: insets.bottom + 110, opacity: shown },
        { transform: [{ translateY: shown.interpolate({ inputRange: [0, 1], outputRange: [10, 0] }) }] },
      ]}
    >
      <Text style={styles.noticeText}>{text}</Text>
    </Animated.View>
  ) : null;

  return { notice, say: (what) => tell(`${what} is not built yet.`), tell };
}

/** Numbers as the app writes them: 4,713. */
export const number = (n: number) => Math.round(n).toLocaleString('en-US');

export const text = StyleSheet.create({
  /** Running text. */
  body: { fontFamily: fonts.sans, fontSize: 15, lineHeight: 22, color: colors.ink },
  soft: { fontFamily: fonts.sans, fontSize: 13, lineHeight: 18, color: colors.soft },
  /** A serif line that leads a section or an empty state. */
  lead: { fontFamily: fonts.serif, fontSize: 28, lineHeight: 34, color: colors.ink },
});

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: colors.black },
  headingRow: { flexDirection: 'row', alignItems: 'center', gap: 8, paddingLeft: 20, paddingRight: 16 },
  heading: { flex: 1, fontFamily: fonts.serif, fontSize: 36, lineHeight: 48, letterSpacing: -0.3, color: colors.ink },
  titleRow: { flexDirection: 'row', alignItems: 'center', gap: 4, paddingHorizontal: 12, minHeight: 48 },
  backButton: { width: 44, height: 44, alignItems: 'center', justifyContent: 'center' },
  titleText: { flex: 1, minWidth: 0 },
  title: { fontFamily: fonts.serif, fontSize: 22, lineHeight: 26, color: colors.ink },
  subtitle: { fontFamily: fonts.sans, fontSize: 12, lineHeight: 18, color: colors.soft },
  body: { paddingHorizontal: 16, paddingTop: 12, gap: 12 },
  footer: { paddingHorizontal: 16, paddingTop: 12, gap: 10 },
  round: { width: 44, height: 44, borderRadius: 22, alignItems: 'center', justifyContent: 'center' },

  cap: {
    marginTop: 6,
    marginHorizontal: 2,
    marginBottom: -6,
    fontFamily: fonts.medium,
    fontSize: 12,
    lineHeight: 16,
    letterSpacing: 0.9,
    textTransform: 'uppercase',
    color: colors.soft,
  },
  card: { borderWidth: 1, borderColor: colors.raised2, borderRadius: 14, backgroundColor: '#0f0e0d', overflow: 'hidden' },
  row: { flexDirection: 'row', alignItems: 'center', gap: 12, paddingVertical: 6, paddingHorizontal: 14 },
  rowLine: { borderTopWidth: 1, borderTopColor: colors.raised2 },
  rowText: { flex: 1, minWidth: 0 },
  rowLabel: { fontFamily: fonts.sans, fontSize: 15, lineHeight: 20, color: colors.ink },
  sub: { fontFamily: fonts.sans, fontSize: 13, lineHeight: 18, color: colors.soft },
  end: { fontFamily: fonts.sans, fontSize: 13, color: colors.soft },
  pressed: { opacity: 0.6 },
  radio: { width: 20, height: 20, borderRadius: 10, borderWidth: 1.5, borderColor: colors.line2, alignItems: 'center', justifyContent: 'center' },
  radioOn: { borderColor: colors.ember },
  radioDot: { width: 10, height: 10, borderRadius: 5, backgroundColor: colors.ember },

  primary: { height: 52, borderRadius: 26, backgroundColor: colors.ember, alignItems: 'center', justifyContent: 'center' },
  primaryText: { fontFamily: fonts.semibold, fontSize: 16, color: colors.onEmber },
  secondary: { height: 50, borderRadius: 25, borderWidth: 1, borderColor: colors.line2, alignItems: 'center', justifyContent: 'center' },
  secondaryText: { fontFamily: fonts.medium, fontSize: 15, color: colors.ink },

  segments: { flexDirection: 'row', padding: 3, borderRadius: 13, backgroundColor: colors.raised },
  segment: { flex: 1, height: 44, borderRadius: 10, alignItems: 'center', justifyContent: 'center', paddingHorizontal: 4 },
  segmentOn: { backgroundColor: colors.line },
  segmentText: { fontFamily: fonts.medium, fontSize: 13 },

  bar: { height: 4, borderRadius: 2, backgroundColor: colors.line, overflow: 'hidden' },
  barFill: { height: 4, borderRadius: 2, backgroundColor: colors.ember },
  field: {
    height: 48,
    paddingHorizontal: 14,
    borderWidth: 1,
    borderColor: colors.line,
    borderRadius: 12,
    backgroundColor: '#0f0e0d',
    color: colors.ink,
    fontFamily: fonts.sans,
    fontSize: 15,
  },
  chip: { height: 28, paddingHorizontal: 10, borderWidth: 1, borderColor: colors.line, borderRadius: 14, justifyContent: 'center' },
  chipText: { fontFamily: fonts.medium, fontSize: 12 },

  notice: {
    position: 'absolute',
    left: 16,
    right: 16,
    paddingVertical: 12,
    paddingHorizontal: 16,
    borderRadius: 14,
    borderWidth: 1,
    borderColor: colors.line2,
    backgroundColor: colors.raised2,
  },
  noticeText: { fontFamily: fonts.medium, fontSize: 14, lineHeight: 20, color: colors.ink },
});
