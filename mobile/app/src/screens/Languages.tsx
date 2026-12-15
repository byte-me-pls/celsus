import { useState } from 'react';
import { StyleSheet, Text, View } from 'react-native';

import { Icon } from '../components/Icon';
import { languages } from '../languages';
import { useStore } from '../store';
import { colors } from '../theme';
import { Cap, Card, Field, Radio, Row, Screen, Sub, text } from '../ui';

type Language = (typeof languages)[number];

/** Languages written from right to left, which the design marks in the list. */
const rightToLeft = new Set<string>(['ar', 'fa', 'he', 'ur']);

/** Each language by its own name, in the order of the English names. */
const sorted = [...languages].sort((a, b) => a.name.localeCompare(b.name));

const note = (l: Language) => (rightToLeft.has(l.code) ? `${l.name} · right to left` : l.name);

/** Choose the language translations are made into. */
export function Languages() {
  const store = useStore();
  const target = store.settings.target;
  // The language in use when the screen opened stays at the top, so rows do not jump as another is chosen.
  const [last] = useState(target);
  const [query, setQuery] = useState('');

  const wanted = query.trim().toLowerCase();
  const found = wanted
    ? sorted.filter((l) => l.name.toLowerCase().includes(wanted) || l.own.toLowerCase().includes(wanted) || l.code === wanted)
    : sorted.filter((l) => l.code !== last);
  const recent = sorted.filter((l) => l.code === last);

  const list = (label: string, items: Language[], end: (l: Language) => string) => (
    <View accessibilityRole="radiogroup" accessibilityLabel={label}>
      <Card>
        {items.map((l, i) => (
          <Row
            key={l.code}
            first={i === 0}
            minHeight={48}
            label={l.own}
            end={end(l)}
            left={<Radio on={l.code === target} />}
            onPress={() => store.set({ target: l.code })}
          />
        ))}
      </Card>
    </View>
  );

  return (
    <Screen title="Translate into">
      <View>
        <Field
          value={query}
          onChangeText={setQuery}
          placeholder={`Search ${languages.length} languages`}
          accessibilityLabel="Search languages"
          autoCorrect={false}
          autoCapitalize="none"
          returnKeyType="search"
          style={styles.search}
        />
        <View style={styles.searchIcon} pointerEvents="none">
          <Icon name="search" color={colors.soft} size={20} />
        </View>
      </View>

      {wanted ? (
        found.length > 0 ? (
          list('Languages found', found, note)
        ) : (
          <View style={styles.empty}>
            <View style={styles.rule} />
            <Text style={text.lead}>No language by that name</Text>
            <Sub>Celsus translates into {languages.length} languages so far.</Sub>
          </View>
        )
      ) : (
        <>
          {recent.length > 0 && (
            <>
              <Cap>Recent</Cap>
              {list('Recent languages', recent, (l) => (l.own === l.name ? 'Last used' : `${l.name} · last used`))}
            </>
          )}
          <Cap>All languages</Cap>
          {list('All languages', found, note)}
        </>
      )}
    </Screen>
  );
}

const styles = StyleSheet.create({
  search: { paddingLeft: 44, borderRadius: 24 },
  searchIcon: { position: 'absolute', left: 14, top: 0, bottom: 0, justifyContent: 'center' },
  empty: { gap: 8, paddingTop: 8 },
  rule: { height: 1, backgroundColor: colors.line, marginBottom: 8 },
});
