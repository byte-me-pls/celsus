import { useEffect, useRef } from 'react';
import { Animated, Pressable, StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { type TabName, useNav } from '../nav';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Icon, type IconName } from './Icon';

const tabs: { tab: TabName; label: string; icon: IconName }[] = [
  { tab: 'library', label: 'Library', icon: 'library' },
  { tab: 'translations', label: 'Translations', icon: 'translations' },
  { tab: 'account', label: 'Account', icon: 'account' },
];

/** The floating bar: where you are, and the camera beside it. Shown on the three tabs' own screens. */
export function TabBar() {
  const insets = useSafeAreaInsets();
  const nav = useNav();
  const { jobs } = useStore();
  const running = jobs.filter((job) => job.state === 'running').length;
  const hidden = nav.deep || nav.barHidden;
  const away = useRef(new Animated.Value(hidden ? 1 : 0)).current;
  useEffect(() => {
    Animated.timing(away, { toValue: hidden ? 1 : 0, duration: 220, useNativeDriver: true }).start();
  }, [hidden, away]);

  return (
    <Animated.View
      pointerEvents={hidden ? 'none' : 'box-none'}
      accessibilityRole="tablist"
      style={[
        styles.bar,
        { bottom: Math.max(insets.bottom, 10) + 16 },
        { opacity: away.interpolate({ inputRange: [0, 1], outputRange: [1, 0] }) },
        { transform: [{ translateY: away.interpolate({ inputRange: [0, 1], outputRange: [0, 24] }) }] },
      ]}
    >
      <View style={styles.capsule}>
        {tabs.map(({ tab, label, icon }) => {
          const on = tab === nav.tab;
          const badge = tab === 'translations' && !on && running > 0;
          return (
            <Pressable
              key={tab}
              onPress={() => nav.go(tab)}
              accessibilityRole="tab"
              accessibilityLabel={badge ? `${label}, ${running} in progress` : label}
              accessibilityState={{ selected: on }}
              style={[styles.tab, on ? styles.tabOn : styles.tabOff]}
            >
              <Icon name={icon} color={on ? colors.ember : colors.ink2} size={on ? 20 : 22} weight={on ? 1.8 : 1.7} />
              {on && <Text style={styles.label}>{label}</Text>}
              {badge && (
                <View style={styles.badge}>
                  <Text style={styles.badgeText}>{running}</Text>
                </View>
              )}
            </Pressable>
          );
        })}
      </View>
      <Pressable
        onPress={() => nav.push({ name: 'camera' })}
        accessibilityRole="button"
        accessibilityLabel="Capture a page"
        style={styles.camera}
      >
        <Icon name="camera" color={colors.onEmber} size={24} />
      </Pressable>
    </Animated.View>
  );
}

const styles = StyleSheet.create({
  bar: { position: 'absolute', left: 16, right: 16, flexDirection: 'row', gap: 10 },
  capsule: {
    flex: 1,
    height: 64,
    paddingHorizontal: 8,
    flexDirection: 'row',
    alignItems: 'center',
    justifyContent: 'space-between',
    borderWidth: 1,
    borderColor: colors.line,
    borderRadius: 32,
    backgroundColor: 'rgba(22,21,19,0.96)',
  },
  tab: { height: 48, borderRadius: 24, flexDirection: 'row', alignItems: 'center', justifyContent: 'center', gap: 8 },
  tabOn: { paddingHorizontal: 18, backgroundColor: colors.line },
  tabOff: { width: 64 },
  label: { fontFamily: fonts.medium, fontSize: 14, color: colors.ink },
  camera: { width: 64, height: 64, borderRadius: 32, backgroundColor: colors.ember, alignItems: 'center', justifyContent: 'center' },
  badge: { position: 'absolute', left: 36, top: 6, minWidth: 16, height: 16, borderRadius: 8, paddingHorizontal: 3, backgroundColor: colors.ember, alignItems: 'center', justifyContent: 'center' },
  badgeText: { fontFamily: fonts.semibold, fontSize: 10, lineHeight: 14, color: colors.onEmber },
});
