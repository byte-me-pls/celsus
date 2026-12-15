import { Pressable, StyleSheet, Text, View } from 'react-native';

import { useNav } from '../nav';
import { offered, pagesOf } from '../service';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Screen, Sub, number, useNotBuilt } from '../ui';

/** Stands where a price or a number of pages will go once one is decided. */
const DASH = '—';

/** The plans a reader could take: free, the student subscription, or a pack of pages. */
export function Plans() {
  const { notice, say } = useNotBuilt();
  const nav = useNav();
  const { account, allowance } = useStore();
  const buy = () => say('Buying pages');
  const left = allowance ? pagesOf(allowance.freeLeft + allowance.boughtLeft) : null;
  const resets = allowance?.resetsOn
    ? new Date(`${allowance.resetsOn}T00:00:00Z`).toLocaleDateString('en-US', { month: 'long', day: 'numeric', timeZone: 'UTC' })
    : null;

  return (
    <Screen title="Page allowance">
      <View style={styles.allowance}>
        <Text style={styles.allowanceValue} accessibilityLabel={left === null ? 'Pages left: not known' : undefined}>
          {left === null ? DASH : number(left)} pages
        </Text>
        <Text style={styles.allowanceNote}>
          {allowance
            ? `${number(pagesOf(allowance.freeEachMonth))} free every month${resets ? `, back on ${resets}` : ''}`
            : account
              ? 'Could not be read just now'
              : 'Sign in to get free pages every month'}
        </Text>
        {!account && offered && (
          <Pressable onPress={() => nav.push({ name: 'signIn' })} accessibilityRole="button" style={styles.restore}>
            <Text style={[styles.restoreText, { color: colors.ember }]}>Sign in</Text>
          </Pressable>
        )}
      </View>

      <View style={styles.plan}>
        <Text style={styles.name} accessibilityRole="header">
          Free
        </Text>
        <Text style={styles.body}>
          Reader, shelf and fit-to-phone layout. 20 translated pages a month when signed in, unlimited with your own
          key.
        </Text>
      </View>

      <View style={[styles.plan, styles.student]}>
        <View style={styles.head}>
          <Text style={styles.name} accessibilityRole="header">
            Student
          </Text>
          <Text style={styles.price} accessibilityLabel="Price per month not set">
            {DASH} / month
          </Text>
        </View>
        <View style={styles.points}>
          {[
            'Pages every month, no key to set up',
            'Library and reading position sync across devices',
          ].map((point) => (
            <View key={point} style={styles.point}>
              <Text style={styles.body}>•</Text>
              <Text style={[styles.body, { flex: 1 }]}>{point}</Text>
            </View>
          ))}
        </View>
        <View style={styles.buttons}>
          <Button label="Start monthly" filled onPress={buy} />
          <Button label={`Semester · ${DASH}`} says="Semester, price not set" onPress={buy} />
        </View>
      </View>

      <View style={[styles.plan, { paddingBottom: 16, gap: 10 }]}>
        <View>
          <Text style={styles.name} accessibilityRole="header">
            Page pack
          </Text>
          <Text style={[styles.body, { marginTop: 2 }]}>No subscription, never expires. For the occasional book.</Text>
        </View>
        <View style={styles.buttons}>
          <Button label={`300 pages · ${DASH}`} says="300 pages, price not set" small onPress={buy} />
          <Button label={`1,000 pages · ${DASH}`} says="1,000 pages, price not set" small onPress={buy} />
        </View>
      </View>

      <Sub style={styles.aside}>Prices are not set yet, and buying is not built.</Sub>
      <Sub style={styles.aside}>
        A page is counted as about 1,800 characters of text to translate. A request the model does not answer, or
        answers with too little room, uses nothing; an answer that cannot be used and is asked for again is counted
        again.
      </Sub>
      <Pressable onPress={() => say('Restoring purchases')} accessibilityRole="button" style={styles.restore}>
        <Text style={styles.restoreText}>Restore purchases</Text>
      </Pressable>
      {notice}
    </Screen>
  );
}

/** The plans' own buttons: squarer than the app's main ones, two to a row. */
function Button({
  label,
  says,
  filled,
  small,
  onPress,
}: {
  label: string;
  says?: string;
  filled?: boolean;
  small?: boolean;
  onPress: () => void;
}) {
  return (
    <Pressable
      onPress={onPress}
      accessibilityRole="button"
      accessibilityLabel={says}
      style={({ pressed }) => [styles.button, filled ? styles.filled : styles.outlined, pressed && { opacity: 0.6 }]}
    >
      <Text
        numberOfLines={1}
        style={
          filled
            ? styles.filledText
            : [styles.outlinedText, small && { fontSize: 14 }]
        }
      >
        {label}
      </Text>
    </Pressable>
  );
}

const styles = StyleSheet.create({
  allowance: {
    flexDirection: 'row',
    alignItems: 'baseline',
    justifyContent: 'space-between',
    paddingTop: 14,
    paddingHorizontal: 16,
    paddingBottom: 16,
    borderRadius: 14,
    backgroundColor: colors.raised,
  },
  allowanceValue: { fontFamily: fonts.serif, fontSize: 34, lineHeight: 38, color: colors.ink },
  allowanceNote: { fontFamily: fonts.sans, fontSize: 13, color: colors.soft },
  plan: { paddingVertical: 14, paddingHorizontal: 16, borderWidth: 1, borderColor: colors.line, borderRadius: 14, gap: 4 },
  student: { padding: 16, paddingVertical: 16, borderWidth: 1.5, borderColor: colors.ember, backgroundColor: '#0f0e0d', gap: 10 },
  head: { flexDirection: 'row', alignItems: 'center', justifyContent: 'space-between' },
  name: { fontFamily: fonts.semibold, fontSize: 16, lineHeight: 22, color: colors.ink },
  price: { fontFamily: fonts.semibold, fontSize: 14, color: colors.ember },
  body: { fontFamily: fonts.sans, fontSize: 14, lineHeight: 20, color: colors.ink2 },
  points: { gap: 4 },
  point: { flexDirection: 'row', gap: 8, paddingLeft: 4 },
  buttons: { flexDirection: 'row', gap: 10 },
  button: { flex: 1, height: 48, borderRadius: 12, alignItems: 'center', justifyContent: 'center', paddingHorizontal: 6 },
  filled: { backgroundColor: colors.ember },
  outlined: { borderWidth: 1, borderColor: colors.line2 },
  filledText: { fontFamily: fonts.semibold, fontSize: 15, color: colors.onEmber },
  outlinedText: { fontFamily: fonts.medium, fontSize: 15, color: colors.ink },
  aside: { marginHorizontal: 2 },
  restore: { height: 44, alignItems: 'center', justifyContent: 'center' },
  restoreText: { fontFamily: fonts.medium, fontSize: 14, color: colors.ink2 },
});
