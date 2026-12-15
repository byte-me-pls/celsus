import { Pressable, ScrollView, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { useNav } from '../nav';
import { offered } from '../service';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Primary, Secondary, Sub, useNotBuilt } from '../ui';

/** The row of book backs under the introduction: width, height and cloth of each, as drawn in the design. */
const backs: [number, number, string][] = [
  [46, 92, '#24382e'],
  [40, 78, '#cdbb98'],
  [50, 104, '#4f2622'],
  [42, 86, '#222c40'],
  [52, 98, '#e6dac4'],
  [40, 74, '#6e5a48'],
  [48, 90, '#b5622e'],
];

const points: [string, string][] = [
  ['The page stays put', 'Tables, formulas and figures stay as they are. Text never overflows or gets cut.'],
  ['Your document stays on your phone', 'Only the text to translate is sent, never the PDF itself.'],
  ['Works from paper too', 'Photograph a page. It is straightened, then translated.'],
];

/** Shown once, the first time the app is opened, on top of the library. */
export function Welcome() {
  const insets = useSafeAreaInsets();
  const nav = useNav();
  const store = useStore();
  const { notice, say } = useNotBuilt();

  // Every way out marks the welcome as seen, so it does not come back.
  const leave = (sample: boolean) => {
    store.set(sample ? { welcomed: true, sample: true } : { welcomed: true });
    nav.go('library');
  };

  return (
    <View style={[styles.screen, { paddingTop: insets.top + 6 }]}>
      <ScrollView contentContainerStyle={[styles.body, { paddingBottom: insets.bottom + 16 }]}>
        <View style={styles.top}>
          <Text style={styles.name} accessibilityRole="header">
            Celsus
          </Text>
          <Text style={styles.promise}>
            Read books and lecture notes in your own language, with every page laid out as it was.
          </Text>
          <View style={styles.shelf} accessibilityElementsHidden importantForAccessibility="no-hide-descendants">
            {backs.map(([width, height, cloth]) => (
              <View key={cloth} style={[styles.back, { width, height, backgroundColor: cloth }]} />
            ))}
          </View>
          <View style={styles.points}>
            {points.map(([title, line]) => (
              <View key={title}>
                <Text style={styles.pointTitle}>{title}</Text>
                <Sub style={styles.pointLine}>{line}</Sub>
              </View>
            ))}
            {/* The three lines above say what Celsus is for; this one says where this version stands. */}
            <Sub>
              {offered
                ? 'In this version you can add, read and translate PDFs. Sign in with your email to translate with Celsus, or use a key of your own.'
                : 'In this version you can add, read and translate PDFs. Without a key of your own, translating goes to a test provider inside the app, which shows the page being rebuilt but translates nothing.'}
            </Sub>
          </View>
        </View>

        <View style={styles.actions}>
          <Primary label="Continue with Apple" onPress={() => say('Signing in with Apple')} />
          <Secondary label="Continue with Google" onPress={() => say('Signing in with Google')} />
          {offered && (
            <Secondary
              label="Continue with email"
              onPress={() => {
                store.set({ welcomed: true });
                nav.replace({ name: 'signIn' });
              }}
            />
          )}
          <Pressable
            onPress={() => leave(false)}
            accessibilityRole="button"
            style={({ pressed }) => [styles.quiet, pressed && styles.pressed]}
          >
            <Text style={styles.quietText}>Try without an account</Text>
          </Pressable>
          <Pressable
            onPress={() => leave(true)}
            accessibilityRole="button"
            style={({ pressed }) => [styles.quiet, styles.quieter, pressed && styles.pressed]}
          >
            <Text style={[styles.quietText, { color: colors.soft }]}>Look around with sample books</Text>
          </Pressable>
        </View>
      </ScrollView>
      {notice}
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: colors.black },
  // Grows to the height of the screen so the buttons sit at the bottom, and scrolls on a short phone.
  body: { flexGrow: 1, paddingHorizontal: 16, justifyContent: 'space-between', gap: 24 },
  top: { gap: 14, paddingTop: 28 },
  name: { fontFamily: fonts.serif, fontSize: 60, lineHeight: 64, letterSpacing: -1, color: colors.ink },
  promise: { fontFamily: fonts.sans, fontSize: 18, lineHeight: 25, color: colors.ink2 },
  shelf: {
    height: 112,
    flexDirection: 'row',
    alignItems: 'flex-end',
    gap: 3,
    overflow: 'hidden',
    borderBottomWidth: 1,
    borderBottomColor: colors.line2,
  },
  back: {
    borderTopLeftRadius: 3,
    borderTopRightRadius: 3,
    borderWidth: 1,
    borderBottomWidth: 0,
    borderColor: 'rgba(255,255,255,0.08)',
  },
  points: { gap: 14, marginTop: 6 },
  pointTitle: { fontFamily: fonts.semibold, fontSize: 16, lineHeight: 22, color: colors.ink },
  pointLine: { fontSize: 14, lineHeight: 20 },
  actions: { gap: 10, paddingBottom: 10 },
  quiet: { height: 44, alignItems: 'center', justifyContent: 'center' },
  quieter: { marginTop: -10 },
  quietText: { fontFamily: fonts.medium, fontSize: 14, color: colors.ink2 },
  pressed: { opacity: 0.6 },
});
