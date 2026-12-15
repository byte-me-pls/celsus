import { StyleSheet, Text, View } from 'react-native';
import { useSafeAreaInsets } from 'react-native-safe-area-context';

import { colors, fonts } from '../theme';

type Props = { heading: string; title: string; text: string; note?: string };

/** A screen whose work is not built yet: it says what will be here, and nothing pretends to work. */
export function Soon({ heading, title, text, note }: Props) {
  const insets = useSafeAreaInsets();
  return (
    <View style={[styles.screen, { paddingTop: insets.top + 6 }]}>
      <Text style={styles.heading} accessibilityRole="header">
        {heading}
      </Text>
      <View style={styles.body}>
        <View style={styles.rule} />
        <Text style={styles.title}>{title}</Text>
        <Text style={styles.text}>{text}</Text>
        {note && <Text style={styles.note}>{note}</Text>}
      </View>
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: colors.black, paddingHorizontal: 20 },
  heading: { fontFamily: fonts.serif, fontSize: 36, lineHeight: 48, letterSpacing: -0.3, color: colors.ink },
  body: { paddingTop: 170 },
  rule: { height: 1, backgroundColor: colors.line2, marginBottom: 28 },
  title: { fontFamily: fonts.serif, fontSize: 28, lineHeight: 34, color: colors.ink },
  text: { marginTop: 8, fontFamily: fonts.sans, fontSize: 15, lineHeight: 22, color: colors.soft },
  note: { marginTop: 20, fontFamily: fonts.sans, fontSize: 13, lineHeight: 20, color: colors.soft },
});
