import { useMemo, useRef, useState } from 'react';
import { PanResponder, StyleSheet, Text, View } from 'react-native';

import { type ReaderPrefs, SIZE_MAX, SIZE_MIN, faceStyle, leading, papers } from '../readerPrefs';
import { useStore } from '../store';
import { colors, fonts } from '../theme';
import { Cap, Card, Row, Screen, Segmented, Toggle, useNotBuilt } from '../ui';

const THUMB = 24;

/** A slider over whole numbers. React Native has none of its own, and no slider package is installed. */
function Slider({
  label,
  min,
  max,
  value,
  onChange,
}: {
  label: string;
  min: number;
  max: number;
  value: number;
  onChange: (value: number) => void;
}) {
  const [width, setWidth] = useState(0);
  // The responder is made once, so what it reads must be kept where it can see the latest.
  const now = useRef({ width, value, min, max, onChange, startX: 0 });
  Object.assign(now.current, { width, value, min, max, onChange });

  const responder = useMemo(() => {
    const at = (x: number) => {
      const s = now.current;
      const run = s.width - THUMB;
      if (run <= 0) return;
      const share = Math.max(0, Math.min(1, (x - THUMB / 2) / run));
      const next = Math.round(s.min + share * (s.max - s.min));
      if (next !== s.value) s.onChange(next);
    };
    return PanResponder.create({
      onStartShouldSetPanResponder: () => true,
      onMoveShouldSetPanResponder: () => true,
      // Hold on to the drag: the screen scrolls, and would otherwise take it.
      onPanResponderTerminationRequest: () => false,
      onPanResponderGrant: (event) => {
        now.current.startX = event.nativeEvent.locationX;
        at(now.current.startX);
      },
      onPanResponderMove: (_, gesture) => at(now.current.startX + gesture.dx),
    });
  }, []);

  const share = (value - min) / (max - min);
  const left = Math.max(0, width - THUMB) * share;
  return (
    <View
      {...responder.panHandlers}
      onLayout={(event) => setWidth(event.nativeEvent.layout.width)}
      accessible
      accessibilityRole="adjustable"
      accessibilityLabel={label}
      accessibilityValue={{ min, max, now: value }}
      accessibilityActions={[{ name: 'increment' }, { name: 'decrement' }]}
      onAccessibilityAction={(event) => {
        const step = event.nativeEvent.actionName === 'increment' ? 1 : -1;
        const next = Math.max(min, Math.min(max, value + step));
        if (next !== value) onChange(next);
      }}
      style={styles.slider}
    >
      {/* Touches land on the slider itself, so the place touched is measured from its left edge. */}
      <View pointerEvents="none" style={styles.track}>
        <View style={[styles.trackFill, { width: left + THUMB / 2 }]} />
      </View>
      <View pointerEvents="none" style={[styles.thumb, { left }]} />
    </View>
  );
}

/** How reflowed text looks in the reader. Every choice is kept, and the reader follows it. */
export function ReaderSettings() {
  const store = useStore();
  const { notice, tell } = useNotBuilt();
  const prefs = store.settings.reader;
  const paper = papers[prefs.paper];
  const change = (patch: Partial<ReaderPrefs>) => store.set({ reader: { ...store.settings.reader, ...patch } });

  return (
    <View style={styles.whole}>
      <Screen title="Reading settings">
        <Card style={[styles.preview, { backgroundColor: prefs.paper === 'black' ? '#0f0e0d' : paper.ground }]}>
          <Text
            style={[
              faceStyle(prefs.face),
              { fontSize: prefs.size, lineHeight: Math.round(prefs.size * leading[prefs.spacing]), color: paper.ink },
            ]}
          >
            The change in the internal energy of a closed system equals the heat supplied minus the work done by the
            system.
          </Text>
        </Card>

        <Cap>Text size</Cap>
        <View style={styles.sizeRow}>
          <Text style={[styles.letter, { fontSize: 15 }]}>A</Text>
          <Slider label="Text size" min={SIZE_MIN} max={SIZE_MAX} value={prefs.size} onChange={(size) => change({ size })} />
          <Text style={[styles.letter, { fontSize: 26 }]}>A</Text>
        </View>

        <Cap>Line spacing</Cap>
        <Segmented
          label="Line spacing"
          value={prefs.spacing}
          onChange={(spacing) => change({ spacing })}
          options={[
            { value: 'tight', label: 'Tight' },
            { value: 'medium', label: 'Medium' },
            { value: 'loose', label: 'Loose' },
          ]}
        />

        <Cap>Typeface</Cap>
        <Segmented
          label="Typeface"
          value={prefs.face}
          onChange={(face) => change({ face })}
          options={[
            { value: 'serif', label: 'Serif' },
            { value: 'sans', label: 'Sans' },
            { value: 'original', label: 'Like the original' },
          ]}
        />

        <Cap>Paper</Cap>
        <Segmented
          label="Paper"
          value={prefs.paper}
          onChange={(paperName) => change({ paper: paperName })}
          options={[
            { value: 'black', label: 'Black' },
            { value: 'parchment', label: 'Parchment' },
            { value: 'white', label: 'White' },
          ]}
        />

        <Card>
          <Row
            first
            label="Tap a sentence to see the original"
            right={
              <Toggle
                label="Tap a sentence to see the original"
                value={prefs.peek}
                onChange={(peek) => {
                  change({ peek });
                  // The choice is kept, but there is no translated sentence to tap until translating exists.
                  tell('Your choice is kept. It needs a translation to act on, and translating is not built yet.');
                }}
              />
            }
          />
          <Row
            label="Keep tables and formulas at original size"
            right={
              <Toggle
                label="Keep tables and formulas at original size"
                value={prefs.keep}
                onChange={(keep) => change({ keep })}
              />
            }
          />
        </Card>
      </Screen>
      {notice}
    </View>
  );
}

const styles = StyleSheet.create({
  whole: { flex: 1 },
  preview: { height: 118, paddingVertical: 14, paddingHorizontal: 16 },
  sizeRow: { flexDirection: 'row', alignItems: 'center', gap: 14, height: 44, paddingHorizontal: 4 },
  letter: { fontFamily: fonts.serif, color: colors.ink },
  slider: { flex: 1, height: 44, justifyContent: 'center' },
  track: { height: 4, borderRadius: 2, backgroundColor: colors.line, overflow: 'hidden' },
  trackFill: { height: 4, backgroundColor: colors.ember },
  thumb: { position: 'absolute', top: (44 - THUMB) / 2, width: THUMB, height: THUMB, borderRadius: THUMB / 2, backgroundColor: colors.ember },
});
