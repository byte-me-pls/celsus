import { useEffect, useRef, useState } from 'react';
import { Pressable, StyleSheet, Text, View } from 'react-native';

import { useNav } from '../nav';
import { type Offer, buy, manage, offers, restore, sellable } from '../purchases';
import { allLeft, offered, pagesOf } from '../service';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Screen, Sub, number, useNotBuilt } from '../ui';
import { explain } from '../library';

/** Stands where a price goes until the store has said it. */
const DASH = '—';

const day = (iso: string) =>
  new Date(iso.length === 10 ? `${iso}T00:00:00Z` : iso).toLocaleDateString('en-US', { month: 'long', day: 'numeric', timeZone: 'UTC' });

/** The plans a reader can take: free, the monthly plan, or a pack of pages. */
export function Plans() {
  const { notice, tell } = useNotBuilt();
  const nav = useNav();
  const { account, allowance, refreshAccount } = useStore();
  const [shop, setShop] = useState<{ pack?: Offer; plan?: Offer } | null>(null);
  const [busy, setBusy] = useState(false);
  const left = allowance ? pagesOf(allLeft(allowance)) : null;
  const resets = allowance?.resetsOn ? day(allowance.resetsOn) : null;
  const onPlan = !!allowance?.planUntil;

  // The notice's function is made anew each time the screen draws; the store is asked once for each reader.
  const told = useRef(tell);
  told.current = tell;
  const reader = account?.id;
  useEffect(() => {
    if (!reader || !sellable) return;
    let alive = true;
    offers(reader)
      .then((found) => alive && setShop(found))
      .catch((error) => alive && told.current(`The store could not be reached. ${explain(error)}`));
    return () => {
      alive = false;
    };
  }, [reader]);

  /** What was bought reaches the allowance by the store's message to Celsus, a few seconds later. */
  const settle = () => {
    for (const wait of [2_000, 6_000, 15_000]) setTimeout(refreshAccount, wait);
  };

  const take = async (offer?: Offer) => {
    if (busy) return;
    if (!account) {
      if (offered) nav.push({ name: 'signIn' });
      else tell('Buying pages needs Celsus’s service, which this build is not set up for.');
      return;
    }
    if (!sellable) {
      tell('Buying is not set up in this build.');
      return;
    }
    if (!offer) {
      tell('The store has not said its price yet. Try again in a moment.');
      return;
    }
    setBusy(true);
    try {
      if (await buy(account.id, offer)) {
        tell('Thank you. The pages are added in a few seconds.');
        settle();
      }
    } catch (error) {
      tell(`The purchase did not go through. ${explain(error)}`);
    } finally {
      setBusy(false);
    }
  };

  const bringBack = async () => {
    if (!account || !sellable) {
      tell(account ? 'Buying is not set up in this build.' : 'Sign in first: purchases belong to your account.');
      return;
    }
    setBusy(true);
    try {
      await restore(account.id);
      tell('Asked the store again. Anything bought before is added in a few seconds.');
      settle();
    } catch (error) {
      tell(`The store could not be asked. ${explain(error)}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Screen title="Page allowance">
      <View style={styles.allowance}>
        <Text style={styles.allowanceValue} accessibilityLabel={left === null ? 'Pages left: not known' : undefined}>
          {left === null ? DASH : number(left)} pages
        </Text>
        <Text style={styles.allowanceNote}>
          {allowance
            ? onPlan
              ? `Plan renews ${day(allowance.planUntil)}`
              : `${number(pagesOf(allowance.freeEachMonth))} free every month${resets ? `, back on ${resets}` : ''}`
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
          Reader, shelf, camera and fit-to-phone layout. 20 translated pages a month when signed in, unlimited with
          your own key.
        </Text>
      </View>

      <View style={[styles.plan, styles.student]}>
        <View style={styles.head}>
          <Text style={styles.name} accessibilityRole="header">
            Monthly
          </Text>
          <Text style={styles.price}>{shop?.plan?.price ?? DASH} / month</Text>
        </View>
        <View style={styles.points}>
          {['1,000 pages every month, no key to set up', 'Scanned and photographed pages included', 'Cancel any time in the store'].map(
            (point) => (
              <View key={point} style={styles.point}>
                <Text style={styles.body}>•</Text>
                <Text style={[styles.body, { flex: 1 }]}>{point}</Text>
              </View>
            ),
          )}
        </View>
        <View style={styles.buttons}>
          {onPlan ? (
            <Button label="Manage plan" onPress={manage} />
          ) : (
            <Button label="Start monthly" filled onPress={() => void take(shop?.plan)} />
          )}
        </View>
      </View>

      <View style={[styles.plan, { paddingBottom: 16, gap: 10 }]}>
        <View style={styles.head}>
          <Text style={styles.name} accessibilityRole="header">
            Page pack
          </Text>
          <Text style={styles.price}>{shop?.pack?.price ?? DASH}</Text>
        </View>
        <Text style={styles.body}>1,000 pages. No subscription, never expires. For the occasional book.</Text>
        <View style={styles.buttons}>
          <Button label="Buy 1,000 pages" onPress={() => void take(shop?.pack)} />
        </View>
      </View>

      {!sellable && <Sub style={styles.aside}>Buying is not set up in this build.</Sub>}
      <Sub style={styles.aside}>
        A page is counted as about 1,800 characters of text to translate. Free pages are used first, then the plan’s,
        then those bought. A request the model does not answer uses nothing.
      </Sub>
      <Pressable onPress={() => void bringBack()} accessibilityRole="button" style={styles.restore}>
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
