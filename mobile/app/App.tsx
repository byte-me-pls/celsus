import { useCallback, useRef, useState } from 'react';
import { Pressable, StyleSheet, Text, View } from 'react-native';
import { StatusBar } from 'expo-status-bar';
import * as DocumentPicker from 'expo-document-picker';
import { Book, EngineError, engineVersion } from 'celsus-engine';

import { colors } from './src/theme';

type Reading =
  | { state: 'idle' }
  | { state: 'reading'; name: string; page: number; pages: number }
  | {
      state: 'done';
      name: string;
      pages: number;
      blocks: number;
      protectedBlocks: number;
      pictures: number;
      characters: number;
      failed: number;
      seconds: number;
    }
  | { state: 'failed'; message: string };

/** Let the screen redraw between pages: the engine answers on the thread that draws. */
const breathe = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** What went wrong, in the engine's own words where it said any. */
function explain(error: unknown): string {
  if (EngineError.instanceOf(error)) return error.inner.message;
  return error instanceof Error ? error.message : String(error);
}

export default function App() {
  const [reading, setReading] = useState<Reading>({ state: 'idle' });
  const busy = useRef(false);

  const open = useCallback(async () => {
    if (busy.current) return;
    busy.current = true;
    try {
      const picked = await DocumentPicker.getDocumentAsync({
        type: 'application/pdf',
        copyToCacheDirectory: true,
      });
      if (picked.canceled) return;
      const file = picked.assets[0];
      const started = Date.now();
      const book = Book.open(decodeURIComponent(file.uri.replace(/^file:\/\//, '')));
      try {
        const pages = book.pageCount();
        let [blocks, protectedBlocks, pictures, characters, failed] = [0, 0, 0, 0, 0];
        for (let page = 1; page <= pages; page++) {
          try {
            const summary = book.pageSummary(page);
            blocks += summary.blocks;
            protectedBlocks += summary.protectedBlocks;
            pictures += summary.pictures;
            characters += Number(summary.characters);
          } catch {
            failed += 1;
          }
          if (page % 4 === 0 || page === pages) {
            setReading({ state: 'reading', name: file.name, page, pages });
            await breathe();
          }
        }
        setReading({
          state: 'done',
          name: file.name,
          pages,
          blocks,
          protectedBlocks,
          pictures,
          characters,
          failed,
          seconds: (Date.now() - started) / 1000,
        });
      } finally {
        (book as Book).uniffiDestroy();
      }
    } catch (error) {
      setReading({ state: 'failed', message: explain(error) });
    } finally {
      busy.current = false;
    }
  }, []);

  return (
    <View style={styles.screen}>
      <StatusBar style="light" />
      <Text style={styles.title}>Celsus</Text>
      <Text style={styles.soft}>Engine {engineVersion()}, running on this phone</Text>

      <View style={styles.card}>
        {reading.state === 'idle' && (
          <Text style={styles.soft}>Pick a PDF to see what the engine finds on its pages. The file stays on the phone.</Text>
        )}
        {reading.state === 'reading' && (
          <>
            <Text style={styles.name} numberOfLines={1}>{reading.name}</Text>
            <Text style={styles.soft}>
              Reading page {reading.page} of {reading.pages}
            </Text>
            <View style={styles.track}>
              <View style={[styles.fill, { width: `${(reading.page / reading.pages) * 100}%` }]} />
            </View>
          </>
        )}
        {reading.state === 'done' && (
          <>
            <Text style={styles.name} numberOfLines={1}>{reading.name}</Text>
            <Row label="Pages" value={reading.pages} />
            <Row label="Blocks to translate" value={reading.blocks} />
            <Row label="Blocks kept as they are" value={reading.protectedBlocks} />
            <Row label="Pictures" value={reading.pictures} />
            <Row label="Characters to translate" value={reading.characters} />
            {reading.failed > 0 && <Row label="Pages that could not be read" value={reading.failed} />}
            <Text style={styles.soft}>Read in {reading.seconds.toFixed(1)} s</Text>
          </>
        )}
        {reading.state === 'failed' && <Text style={styles.error}>{reading.message}</Text>}
      </View>

      <Pressable
        onPress={open}
        disabled={reading.state === 'reading'}
        style={({ pressed }) => [styles.button, (pressed || reading.state === 'reading') && styles.pressed]}
      >
        <Text style={styles.buttonText}>Open a PDF</Text>
      </Pressable>
    </View>
  );
}

function Row({ label, value }: { label: string; value: number }) {
  return (
    <View style={styles.row}>
      <Text style={styles.soft}>{label}</Text>
      <Text style={styles.value}>{value.toLocaleString('en-US')}</Text>
    </View>
  );
}

const styles = StyleSheet.create({
  screen: { flex: 1, backgroundColor: colors.ground, paddingHorizontal: 24, paddingTop: 96, gap: 8 },
  title: { color: colors.ink, fontSize: 40, fontFamily: 'serif' },
  soft: { color: colors.soft, fontSize: 15, lineHeight: 22 },
  card: { backgroundColor: colors.raised, borderRadius: 20, padding: 20, gap: 10, marginTop: 28 },
  name: { color: colors.ink, fontSize: 17, fontWeight: '600' },
  row: { flexDirection: 'row', justifyContent: 'space-between', alignItems: 'baseline', gap: 16 },
  value: { color: colors.ink, fontSize: 15, fontVariant: ['tabular-nums'] },
  track: { height: 4, borderRadius: 2, backgroundColor: colors.line, overflow: 'hidden' },
  fill: { height: 4, backgroundColor: colors.ember },
  error: { color: colors.ember, fontSize: 15, lineHeight: 22 },
  button: { backgroundColor: colors.ember, borderRadius: 999, paddingVertical: 16, alignItems: 'center', marginTop: 20 },
  pressed: { opacity: 0.6 },
  buttonText: { color: colors.ground, fontSize: 16, fontWeight: '600' },
});
